# Semantic checks

The constraints of C that the grammar (`examples/c.polyacc`) cannot express, as GCC 13 enforces
them. The Python implementation is `src/polycparser/semantics.py`; the acceptance tests are
[`tests/test_semantics.py`](tests/test_semantics.py), whose snippets were all run through GCC 13.

## Conventions

* **Modes.** polycparser's ISO dialects (`c89` ... `c23`) model `gcc -std=cXX -pedantic-errors`; the
  GNU dialects (`gnu89` ... `gnu23`) model plain `gcc -std=gnuXX`. Below, **all** means GCC errors
  in every `-std`, with or without `-pedantic-errors`. **ISO only** means GCC emits a pedantic
  warning (`pedwarn`), which `-pedantic-errors` makes an error: reported only in the ISO dialects.
* **Pedantic warnings are not reported in system headers** (linemarker flag 3), as in GCC. The
  ones GCC tags `[-Wpedantic]` / `[-Wlong-long]` / `[-Wimplicit-int]` are also silenced by
  `__extension__` before the declaration (the AST drops `__extension__`, so the check looks for it
  in the source text between the start of the declaration and its first specifier). Untagged
  pedwarns (`pedwarn (loc, 0, ...)` in GCC: "variable 'x' declared 'inline'", "useless type name
  in empty declaration", ...) are not silenced by `__extension__`.
* **Reserved spellings are not diagnosed.** As everywhere in polycparser, GNU extensions and newer
  features spelled with reserved names are accepted in every dialect: GCC's "ISO C90 does not
  support complex types", "ISO C90 does not support boolean types", "ISO C99 does not support
  '_Thread_local'", "ISO C99 does not support '_Static_assert'", "ISO C99 does not support
  '_Alignas'", "ISO C does not support '__int128' types", "ISO C does not support the '_Float128'
  type", ... are not reported.
* **Messages** are GCC's with ASCII quotes (`'x'`, as with `LANG=C`). **Positions** are those of the
  construct in error (the specifier, the declarator's name, the label, the statement). GCC
  sometimes reports `input_location` instead, i.e. the start of the external declaration (noted
  "GCC: decl start" below).
* No types are built. A check applies only when the declaration as written decides it; anything
  whose type comes from a typedef name or `typeof` is left alone (e.g. `F f;` with `F` a function
  typedef may declare a function).

## Storage-class specifiers (C11 6.7.1, GCC `declspecs_add_scspec`, `grokdeclarator`)

Specifiers are processed in order, as GCC does:

| Message | Modes | Notes |
|---|---|---|
| `multiple storage classes in declaration specifiers` | all | `static extern int x;` (GCC: decl start). `_Thread_local` combines with `static`/`extern` only. C23: `static auto int x;` too |
| `duplicate 'static'` (the spelling of the specifier) | all | `static static int x;` (GCC: decl start) |
| `duplicate '_Thread_local' or '__thread'` | all | |
| `'__thread' before 'static'` / `'__thread' before 'extern'` | all | only the `__thread` spelling; `_Thread_local static` is fine. The AST does not keep the spelling: it is read from the source text |
| `'_Thread_local' used with 'typedef'` / `'auto'` / `'register'` / `'constexpr'` | all | the first name is the thread specifier's spelling when it comes second (`typedef __thread int T` → `'__thread' used with 'typedef'`), else `'__thread'` or `'_Thread_local'` (`thread_local` prints as `'_Thread_local'`) |
| `'constexpr' used with 'extern'` / `'typedef'` / thread spelling | all (C23) | |
| `'auto' used with 'constexpr'` | c23, gnu23 | C23 `auto` before any type specifier is not a storage class; it becomes one if a type specifier follows (`auto constexpr int`) |
| `duplicate 'auto'` | all | C23: `auto auto x = 1;` |
| `file-scope declaration of 'x' specifies 'auto'` | all | also for functions. Not for C23 `auto x = 1;` (inferred type) |
| `file-scope declaration of 'x' specifies 'register'` | ISO only | GCC: decl start |
| `register name not specified for 'x'` | all | file-scope `register` object without `asm("reg")` |
| `invalid storage class for function 'f'` | all | file scope: `register`, `_Thread_local`; block scope: `static`, `register`, `_Thread_local`; nested function definitions declared `static` |
| `invalid storage class for function 'g'` | ISO only | block-scope `auto int g(void);` |
| `nested function 'g' declared but never defined` | all | block-scope `auto` function declaration without a nested definition of it in the same block (in ISO modes nested definitions do not parse, so always) |
| `nested function 'h' declared 'extern'` | all (GNU syntax) | |
| `function definition declared 'typedef'` / `'register'` / `'_Thread_local'` (or `'__thread'`) | all | |
| `function definition declared 'auto'` | ISO only | at file scope; GNU modes accept it |
| `function-scope 'x' implicitly auto and declared '_Thread_local'` (or `'__thread'`) | all | block scope without `static`/`extern` |
| `storage class specified for parameter 'x'` / `storage class specified for unnamed parameter` | all | anything but `register`, `_Thread_local` included; also K&R parameter declarations |
| `declaration of static variable 'i' in 'for' loop initial declaration` | all (C99+) | |
| `declaration of 'extern' variable 'i' in 'for' loop initial declaration` | all (C99+) | |
| `declaration of non-variable 'T' in 'for' loop initial declaration` | all (C99+) | typedefs, functions, enumerators. GCC position: the `for` |
| `'struct s' declared in 'for' loop initial declaration` | all (C99+) | a tag defined there, or referenced there for the first time (approximated: never mentioned before in the translation unit). Anonymous `struct { int a; } x` is fine. GCC position: the `for` |
| `'x' has both 'extern' and initializer` | all | block scope only (file scope: warning) |
| `typedef 'T' is initialized (use '__typeof__' instead)` | all | |
| `'constexpr' requires an initialized data declaration` | all (C23) | no initializer, or a function |
| `'constexpr' in empty declaration` | all (C23) | |

## Function specifiers and alignment

| Message | Modes | Notes |
|---|---|---|
| `variable 'x' declared 'inline'` / `'_Noreturn'` | ISO only | untagged pedwarn |
| `typedef 'T' declared 'inline'` / `'_Noreturn'` | ISO only | |
| `parameter 'x' declared 'inline'` / `'_Noreturn'` | ISO only | |
| `cannot inline function 'main'` | ISO only | |
| `'main' declared '_Noreturn'` | ISO only | |
| `'main' is usually a function` | ISO only | `int main;` (GCC: `-Werror=main`, enabled by `-pedantic`) |
| `'inline' in empty declaration` / `'_Noreturn' in empty declaration` | all | `inline struct s { int a; };` |
| `alignment specified for function 'f'` | all | declarations and definitions |
| `alignment specified for typedef 'T'` | all | |
| `alignment specified for 'register' object 'x'` | all | |
| `alignment specified for parameter 'x'` / `... for unnamed parameter` | all | |
| `alignment specified for bit-field 'a'` | all | |
| `requested alignment '3' is not a positive power of 2` | all | `_Alignas(N)` with a foldable N; `_Alignas(0)` is fine; negative values too (`'-1'`). GCC: decl start |

## Type specifiers (GCC `declspecs_add_type`, `finish_declspecs`)

Processed in order; each error names the specifier being added and the one already there, with
GCC's fixed order of names:

| Message | Modes | Notes |
|---|---|---|
| `'long long long' is too long for GCC` | all | |
| `both 'long' and 'short' in declaration specifiers` | all | either order |
| `both 'long long' and 'double' in declaration specifiers` | all | `long double long` too |
| `both 'long' and 'X'` for X = `void`, `_Bool`, `char`, `float`, `__auto_type`, `_FloatN`, `_DecimalN`; `both '__int128' and 'long'` (or `'long' and '__int128'` when `long` comes second) | all | |
| `both 'short' and 'X'` for X = `void`, `_Bool`, `char`, `float`, `double`, `__auto_type`, `__int128`, `_FloatN`, `_DecimalN` | all | |
| `both 'signed' and 'unsigned' in declaration specifiers` | all | |
| `both 'signed'/'unsigned' and 'X'` for X = `void`, `_Bool`, `float`, `double`, `__auto_type`, `_FloatN`, `_DecimalN` | all | |
| `both 'complex' and 'X'` for X = `void`, `_Bool`, `__auto_type`, `_DecimalN` | all | |
| `duplicate 'short'` / `duplicate 'signed'` / `duplicate 'unsigned'` / `duplicate '_Complex'` | all | the spelling as written |
| `two or more data types in declaration specifiers` | all | two of `void`, `char`, `int`, `float`, `double`, `_Bool`, `__int128`, `_FloatN`, ...; or a struct/union/enum, typedef name, `typeof`, `_Atomic(...)`, `__float128`-like names with any other type specifier |
| `ISO C does not support plain 'complex' meaning 'double complex'` | ISO only | `_Complex x;` |
| `ISO C does not support complex integer types` | ISO only | `_Complex int`, `_Complex char`, `_Complex short`, ... |
| `ISO C90 does not support 'long long'` | c89 only | declarations, not type names in expressions (which often come from system macros) |
| `duplicate 'const' declaration specifier` (`volatile`, `restrict`, `_Atomic`) | c89 only | in the specifiers, not in pointer qualifiers |
| `invalid use of 'restrict'` | all | `restrict` among the specifiers of a non-pointer type (`int restrict x;`, `restrict int *p;`, `void g(int restrict a[])`); not with a typedef name. GCC: decl start |
| `imaginary types are not supported` | all | GCC 13 does not know `_Imaginary` (it gives a syntax error: `expected identifier or '(' before '_Imaginary'`) |

Implicit `int` needs no check: the grammar takes it only where GCC does (c89, and the GNU
dialects; GCC 13 accepts it with a warning in gnu99 ... gnu23 and rejects it with
`-std=c99 -pedantic-errors` and later).

## Declarators

| Message | Modes | Notes |
|---|---|---|
| `'f' declared as function returning a function` / `type name declared as ...` | all | |
| `'g' declared as function returning an array` | all | |
| `declaration of 'h' as array of functions` | all | |
| `declaration of 'a' as array of voids` | all | |
| `size of array 'a' is negative` / `size of unnamed array is negative` | all | foldable sizes |
| `size of array 'a' has non-integer type` | all | `int a[1.5];` |
| `ISO C forbids zero-size array 'a'` | ISO only | |
| `array size missing in 'b'` | all | block scope, no `extern`, no initializer; for `static` in the GNU modes GCC says `storage size of 'b' isn't known` |
| `variable or field 'x' declared void` | all | block-scope objects and struct members of plain `void` type. File-scope `void x;` and `extern void x;` are accepted by GCC |
| `function 'f' is initialized like a variable` | all | |
| `'void' must be the only parameter` | all | an unnamed plain `void` parameter with others or `...` |
| `'void' as only parameter may not be qualified` | all | `f(const void)` |
| `redefinition of parameter 'a'` | all | prototypes (also abstract declarators) and K&R declarations |
| `multiple parameters named 'a'` | all | K&R identifier lists (position: the function name) |
| `declaration for parameter 'c' but no such parameter` | all | K&R |
| `old-style parameter declarations in prototyped function definition` | all | |
| `type of 'b' defaults to 'int'` | ISO only, C99+ | K&R parameter without a declaration (position: the function name) |
| `parameter names (without types) in function declaration` | ISO only | `int f(a, b);` (not a definition) |
| `expected '=', ',', ';', 'asm' or '__attribute__' before '{' token` | all | a function definition whose declarator is not a function declarator (`int x {}`; also `F f {}` with a function typedef) |

## Struct and union members

| Message | Modes | Notes |
|---|---|---|
| `duplicate member 'a'` | all | including members of anonymous structs/unions |
| `field 'f' declared as a function` | all | |
| `negative width in bit-field 'a'` (`'<anonymous>'` for unnamed) | all | |
| `zero width for bit-field 'a'` | all | named only |
| `bit-field 'a' width not an integer constant` | all | float literal widths |
| `width of 'a' exceeds its type` | all | plain integer types only: `_Bool` 1, `char` 8, `short` 16, `int` 32, `long`/`long long` 64 (so never a false positive for `long` on LP64), `__int128` 128 |
| `flexible array member in union` | all | GNU modes too |
| `flexible array member not at end of struct` | all | |
| `flexible array member in a struct with no named members` | all | |
| `ISO C90 does not support flexible array members` | c89 only | |
| `ISO C90 doesn't support unnamed structs/unions` / `ISO C99 ...` | c89 / c99 only | |

Storage classes and function specifiers on members are syntax errors already.

## Empty declarations (GCC `shadow_tag_warned`)

| Message | Modes | Notes |
|---|---|---|
| `'auto' in file-scope empty declaration` / `'register' in ...` | all | |
| `useless type name in empty declaration` | ISO only | `int;`, `typedef int;`, `T;` |
| `unnamed struct/union that defines no instances` | ISO only | `struct { int a; };` at file or block scope |
| `empty declaration` | ISO only | `const;` (c89, where the grammar takes it), when nothing else was reported and there is no tag |

## Scopes and redeclarations (ordinary identifiers and tags)

| Message | Modes | Notes |
|---|---|---|
| `redeclaration of enumerator 'A'` | all | same scope |
| `'x' redeclared as different kind of symbol` | all | same scope: typedef vs not, enumerator vs not, object vs function (when known), a parameter redeclared at the top level of the function body |
| `redeclaration of 'x' with no linkage` | all | block scope, two objects without `extern` (`static` included) |
| `extern declaration of 'x' follows declaration with no linkage` / `declaration of 'x' with no linkage follows extern declaration` | all | block scope |
| `static declaration of 'x' follows non-static declaration` | all | file scope |
| `non-static declaration of 'x' follows static declaration` | all | file-scope objects (functions inherit `static`) |
| `redefinition of 'x'` | all | file scope: two initialized objects, two function definitions. Skipped when either is `inline` or `gnu_inline` (gnu89 `extern inline` allows a second definition; C99 `inline` does not — not reported) |
| `redefinition of typedef 'T'` | ISO c89/c99 only | C11 allows it with the same type |
| `redefinition of 'struct s'` / `redeclaration of 'enum e'` | all | same scope |
| `'s' defined as wrong kind of tag` | all | a definition or `struct s;` against the current scope, a reference against all visible scopes |

## Statements (C11 6.8.1, 6.8.6, GCC's `c_finish_bc_stmt`, `c_add_case_label`, labels)

| Message | Modes | Notes |
|---|---|---|
| `break statement not within loop or switch` | all | only loop and switch *bodies* count (not their controlling expressions); a statement expression inside a loop body is inside it; a nested function starts afresh |
| `continue statement not within a loop` | all | a switch inside a loop is fine |
| `case label not within a switch statement` / `'default' label not within a switch statement` | all | |
| `multiple default labels in one switch` | all | nested switches are separate |
| `duplicate case value` | all | when the new label is a single value |
| `duplicate (or overlapping) case value` | all | when the new label is a GNU range `a ... b`; empty ranges (`3 ... 1`) are ignored (GCC warns) |
| `case label does not reduce to an integer constant` | all | `case 1.0:` |
| `switch jumps into statement expression` | all (GNU syntax) | a case/default inside a statement expression, for a switch outside it |
| `duplicate label 'a'` | all | per function; `__label__` makes block-local labels; nested functions have their own |
| `label 'a' used but not defined` | all | `goto`, `&&a`, `asm goto` labels. Nested functions may use labels the enclosing function declares with `__label__`, so labels are resolved at the end of the outermost function. GCC position: the goto |
| `jump into statement expression` | all (GNU syntax) | `goto` to a label inside a statement expression the goto is not in |
| `static assertion failed: "msg"` / `static assertion failed` | all | foldable conditions; the message is the concatenated string, printed as GCC does (`\012` for a newline, `\"`) |
| `enumerator value for 'B' is not an integer constant` | all | float values |

Labels need no check: a label before a declaration or at the end of a block (`{ a: int x; }`,
`{ a: }`) is a pedantic error in GCC before C23 (`a label can only be part of a statement and a
declaration is not a statement`, `label at end of compound statement`), which the grammar already
rejects in c89 ... c17; GCC accepts both in c23 and in every GNU mode, as the grammar does.

## Constant folding (duplicate cases, sizes, widths, alignments, static assertions)

Integer constant expressions are folded only when their value cannot depend on the target or on
types: decimal, octal, hex and binary literals without `u` suffix whose value fits in a 32-bit
`int`; character constants with one ASCII character (not `U'...'`, not multi-character, not
`'\xff'`, whose value depends on the signedness of `char`); `true`/`false`; unary `- + ~ !`, binary
arithmetic, shifts, comparisons, bitwise and logical operators (short-circuit), `?:`. Anything else
(identifiers and enumeration constants, casts, `sizeof`, unsigned arithmetic, any intermediate value
outside the `int` range, division by zero, shifts by negative or too-large counts, negative left
operands of shifts) makes the value unknown and the check is skipped. Float literals give "a
floating type", for the "not an integer constant" errors.

Corner cases found against GCC:

* Case values are compared as written, before conversion to the controlling type, which matches GCC
  where it matters: `case 300: case 300:` on a `char` is a duplicate, `case 0: case 256:` is not.
  GCC also folds `case -1: case 0xffffffff:` into one value for an `unsigned` switch (but not for
  `long`): missed here, as the controlling type is unknown.
* `void f(void x);` is accepted by GCC 13; `typedef void V; void f(V);` too.
* `extern int x = 1;` at file scope is only a warning; at block scope an error.
* `{ int x; { extern int x; } }` is fine; `{ int x; extern int x; }` is not.
* `static int z; extern int z;` and `static int g(void); int g(void) {}` are fine.
* The C23 `auto`: `auto x = 1;` is fine at file scope in c23/gnu23, `auto int x;` is not.
* gnu17 accepts `auto x = 1;` in a block (implicit int, a warning); polycparser's grammar rejects it
  (a syntax error; not a semantic check).

## Not checked (need types or more)

Conflicting types, `register` variables whose address is taken, `void` function returning a value,
VLAs (C90 and at file scope), jumps into the scope of variably modified types, calls and
assignments, `case` values converted to the controlling type, initializers that are not constant,
`inline` definitions in C99 (`redefinition of 'f'`), `_Alignas` on a tag declaration in C90/C99
(pedantic, reserved spelling), the empty-declaration pedwarns about tags with storage classes or
qualifiers.

## What carries over to C++ (examples/cpp17.polyacc)

Most statement checks carry over unchanged (break/continue placement, case/default outside switch,
duplicate default and case values, duplicate and undefined labels, static assertions). The type
specifier combinations are the same in C++. Storage-class checks carry over with C++'s rules
(`auto` is not a storage class since C++11, `register` is removed in C++17, `thread_local` combines
with `static`/`extern`, `mutable` and member contexts are new). Redeclaration rules differ (C++ has
one definition rule, overloading, and no tentative definitions), so the scope checks would need to
be rewritten.
