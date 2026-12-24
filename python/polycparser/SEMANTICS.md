# Semantic checks

The constraints of C that the grammar (`examples/c/c.polyacc`) cannot express, as GCC 13 enforces
them. The checks are written in Pact in the grammar itself: `check_unit`, the `#[check]` function of
`translation_unit` (in `examples/c/parts/checks.polyacc`, which `examples/c/c.polyacc` imports), so every parser generated from it (Python,
Go, Rust, C, ...) has them, as `check_translation_unit` (`CheckTranslationUnit`, ...), and its
strict parse functions reject what they report as errors. polycparser runs them after parsing;
`src/polycparser/semantics.py` only places their reports in the source files (through the
linemarkers) and drops the pedantic ones located in system headers. The acceptance tests are
[`tests/test_semantics.py`](tests/test_semantics.py), whose snippets were all run through GCC 13.

## Diagnostics, codes and levels

Each check reports a diagnostic declared in the grammar with a code, as
`diagnostic(PC0801) BreakOutside`. polycparser prints it as

```
file.c:3:5: error[PC0801]: break statement not within loop or switch
file.c:4:12: warning[PC0901]: duplicate case value
```

and `Diagnostic.code` holds the code. The name of a diagnostic is the kebab-case of its constructor
(`break-outside`); options take names or codes.

* **Numbering.** `PCxxyy`: `xx` is the category (01 storage classes, 02 function specifiers and
  alignment, 03 type specifiers, 04 declarators, 05 struct and union members, 06 empty
  declarations, 07 scopes and redeclarations, 08 statements, 09 constant evaluation), `yy` numbers
  the diagnostics of a category in order. A code is never reused: a check that is removed keeps its
  code, listed below as reserved (none yet), and new ones take the next number of their category.
* **Levels.** The structural checks (01 to 08) are errors. The results of constant evaluation (09:
  duplicate case values, array sizes and bit-field widths, failed static assertions, alignments)
  are warnings: constant evaluation is local to the checks (it never rewrites the AST) and folds
  only what does not depend on types or the target, so it stays a warning, which GCC reports as an
  error. The diagnostics named `pedantic-...` are GCC's pedantic warnings: errors in the ISO
  dialects (`-pedantic-errors`), not reported in the GNU dialects (the check reports them at level
  none), in system headers, nor (for those GCC tags `-Wpedantic`) after `__extension__`. Those
  decisions are made in the check functions, by dialect.
* **Options.** `werror=True` (`--werror`) reports every warning as an error; `werror=[names or
  codes]` (`--werror=duplicate-case,PC0905`) those only. Naming a `pedantic-...` diagnostic there
  reports it in the GNU dialects too (as `-pedantic-errors` would; not in system headers or after
  `__extension__`). `disable=[names or codes]` (`--disable=...`) does not report those; only
  warnings (09) and pedantic diagnostics can be disabled: disabling an error of C's constraints
  (`break-outside`) raises ValueError (a usage error on the command line), as do unknown names.
  Errors raise CSemanticError (all of them, in the order of the source); warnings go to the
  `warnings` list given to `parse` (the command line prints them).
* **Generated API.** `polycparser.c.DIAGNOSTICS` lists the codes and names,
  `c.diagnostic_info(d)` gives a report's, and `c.Levels` sets levels per diagnostic
  (`Levels.set("PC0901", Level.ERROR)`); `polycparser.semantics.levels(werror, disable)` builds it
  from the options above. The reports carry the diagnostic's fields (`DuplicateCase(1)`,
  `TagRedefined("struct", "s")`), so other messages can be made from them.

* **Depth.** The checks recurse as deep as the AST nests. Lists (declarations, statements,
  initializers, parameters) take no depth: a function that ends in a call of itself is a loop in
  every target. polycparser raises Python's recursion limit for them: from Python
  3.11 on, where calls between Python functions take no C stack, so far that only memory bounds it
  (declarators and blocks nested 300000 deep take 1 GB); on 3.10, to 200000 frames. In the other
  targets they run on the calling thread's stack: Go's grows as needed; with an 8 MB stack,
  generated C handles blocks nested about 15000 deep, Rust 10000 and C++ 3500, and Java and TypeScript
  about 1000 and 800 with their default stacks, so a host that takes untrusted input there should parse on a
  thread with a larger stack. A million declarations in a translation unit work in all of them. A
  few walks still take a frame per element (the names of a struct's or an enum's members, a
  string's characters), in tens of thousands before the stack ends.

| Code | Name | Constructor | Level | Message (example) |
|---|---|---|---|---|
| PC0101 | `multiple-storage-classes` | `MultipleStorageClasses` | error | `multiple storage classes in declaration specifiers` |
| PC0102 | `duplicate-storage-class` | `DuplicateStorageClass(string)` | error | `duplicate 'static'` |
| PC0103 | `duplicate-thread-local` | `DuplicateThreadLocal` | error | `duplicate '_Thread_local' or '__thread'` |
| PC0104 | `storage-class-used-with` | `StorageClassUsedWith(string, string)` | error | `'_Thread_local' used with 'auto'` |
| PC0105 | `thread-before` | `ThreadBefore(string)` | error | `'__thread' before 'static'` |
| PC0106 | `file-scope-auto` | `FileScopeAuto(string)` | error | `file-scope declaration of 'x' specifies 'auto'` |
| PC0107 | `pedantic-file-scope-register` | `PedanticFileScopeRegister(string)` | error (ISO only) | `file-scope declaration of 'x' specifies 'register'` |
| PC0108 | `register-name-missing` | `RegisterNameMissing(string)` | error | `register name not specified for 'x'` |
| PC0109 | `parameter-storage-class` | `ParameterStorageClass(Option<string>)` | error | `storage class specified for parameter 'x'` |
| PC0110 | `function-storage-class` | `FunctionStorageClass(string)` | error | `invalid storage class for function 'f'` |
| PC0111 | `pedantic-auto-function` | `PedanticAutoFunction(string)` | error (ISO only) | `invalid storage class for function 'f'` |
| PC0112 | `definition-storage-class` | `DefinitionStorageClass(string)` | error | `function definition declared 'typedef'` |
| PC0113 | `pedantic-auto-definition` | `PedanticAutoDefinition` | error (ISO only) | `function definition declared 'auto'` |
| PC0114 | `nested-function-extern` | `NestedFunctionExtern(string)` | error | `nested function 'h' declared 'extern'` |
| PC0115 | `block-scope-thread-local` | `BlockScopeThreadLocal(string, string)` | error | `function-scope 'x' implicitly auto and declared '_Thread_local'` |
| PC0116 | `extern-initialized` | `ExternInitialized(string)` | error | `'x' has both 'extern' and initializer` |
| PC0117 | `static-in-for-loop` | `StaticInForLoop(string)` | error | `declaration of static variable 'i' in 'for' loop initial declaration` |
| PC0118 | `extern-in-for-loop` | `ExternInForLoop(string)` | error | `declaration of 'extern' variable 'i' in 'for' loop initial declaration` |
| PC0119 | `constexpr-not-initialized` | `ConstexprNotInitialized` | error | `'constexpr' requires an initialized data declaration` |
| PC0201 | `pedantic-inline` | `PedanticInline{ what: string, name: string }` | error (ISO only) | `variable 'x' declared 'inline'` |
| PC0202 | `pedantic-noreturn` | `PedanticNoreturn{ what: string, name: string }` | error (ISO only) | `variable 'x' declared '_Noreturn'` |
| PC0203 | `pedantic-inline-main` | `PedanticInlineMain` | error (ISO only) | `cannot inline function 'main'` |
| PC0204 | `pedantic-noreturn-main` | `PedanticNoreturnMain` | error (ISO only) | `'main' declared '_Noreturn'` |
| PC0205 | `pedantic-main-not-function` | `PedanticMainNotFunction` | error (ISO only) | `'main' is usually a function` |
| PC0206 | `alignment-specified` | `AlignmentSpecified{ what: string, name: Option<string> }` | error | `alignment specified for function 'f'` |
| PC0301 | `two-or-more-data-types` | `TwoOrMoreDataTypes` | error | `two or more data types in declaration specifiers` |
| PC0302 | `long-long-long` | `LongLongLong` | error | `'long long long' is too long for GCC` |
| PC0303 | `both-specifiers` | `BothSpecifiers(string, string)` | error | `both 'long' and 'short' in declaration specifiers` |
| PC0304 | `duplicate-specifier` | `DuplicateSpecifier(string)` | error | `duplicate 'short'` |
| PC0305 | `imaginary-unsupported` | `ImaginaryUnsupported` | error | `imaginary types are not supported` |
| PC0306 | `pedantic-long-long` | `PedanticLongLong` | error (ISO only) | `ISO C90 does not support 'long long'` |
| PC0307 | `pedantic-plain-complex` | `PedanticPlainComplex` | error (ISO only) | `ISO C does not support plain 'complex' meaning 'double complex'` |
| PC0308 | `pedantic-complex-integer` | `PedanticComplexInteger` | error (ISO only) | `ISO C does not support complex integer types` |
| PC0309 | `pedantic-duplicate-qualifier` | `PedanticDuplicateQualifier(string)` | error (ISO only) | `duplicate 'const' declaration specifier` |
| PC0310 | `invalid-restrict` | `InvalidRestrict` | error | `invalid use of 'restrict'` |
| PC0311 | `void-not-only-parameter` | `VoidNotOnlyParameter` | error | `'void' must be the only parameter` |
| PC0312 | `qualified-void-parameter` | `QualifiedVoidParameter` | error | `'void' as only parameter may not be qualified` |
| PC0401 | `array-of-functions` | `ArrayOfFunctions(string)` | error | `declaration of 'h' as array of functions` |
| PC0402 | `array-of-voids` | `ArrayOfVoids(string)` | error | `declaration of 'a' as array of voids` |
| PC0403 | `function-returning-function` | `FunctionReturningFunction(string)` | error | `'f' declared as function returning a function` |
| PC0404 | `function-returning-array` | `FunctionReturningArray(string)` | error | `'g' declared as function returning an array` |
| PC0405 | `declared-void` | `DeclaredVoid(string)` | error | `variable or field 'x' declared void` |
| PC0406 | `storage-size-unknown` | `StorageSizeUnknown(string)` | error | `storage size of 'b' isn't known` |
| PC0407 | `array-size-missing` | `ArraySizeMissing(string)` | error | `array size missing in 'b'` |
| PC0408 | `typedef-initialized` | `TypedefInitialized(string)` | error | `typedef 'T' is initialized (use '__typeof__' instead)` |
| PC0409 | `function-initialized` | `FunctionInitialized(string)` | error | `function 'f' is initialized like a variable` |
| PC0410 | `definition-not-function` | `DefinitionNotFunction` | error | `expected '=', ',', ';', 'asm' or '__attribute__' before '{' token` |
| PC0411 | `pedantic-parameter-names-only` | `PedanticParameterNamesOnly` | error (ISO only) | `parameter names (without types) in function declaration` |
| PC0412 | `old-style-in-prototype` | `OldStyleInPrototype` | error | `old-style parameter declarations in prototyped function definition` |
| PC0413 | `duplicate-parameter-name` | `DuplicateParameterName(string)` | error | `multiple parameters named 'a'` |
| PC0414 | `no-such-parameter` | `NoSuchParameter(string)` | error | `declaration for parameter 'c' but no such parameter` |
| PC0415 | `pedantic-implicit-int-parameter` | `PedanticImplicitIntParameter(string)` | error (ISO only) | `type of 'b' defaults to 'int'` |
| PC0416 | `parameter-redefinition` | `ParameterRedefinition(string)` | error | `redefinition of parameter 'a'` |
| PC0501 | `duplicate-member` | `DuplicateMember(string)` | error | `duplicate member 'a'` |
| PC0502 | `field-is-function` | `FieldIsFunction(string)` | error | `field 'f' declared as a function` |
| PC0503 | `pedantic-unnamed-member` | `PedanticUnnamedMember(string)` | error (ISO only) | `ISO C90 doesn't support unnamed structs/unions` |
| PC0504 | `flexible-array-in-union` | `FlexibleArrayInUnion` | error | `flexible array member in union` |
| PC0505 | `flexible-array-not-at-end` | `FlexibleArrayNotAtEnd` | error | `flexible array member not at end of struct` |
| PC0506 | `flexible-array-alone` | `FlexibleArrayAlone` | error | `flexible array member in a struct with no named members` |
| PC0507 | `pedantic-flexible-array` | `PedanticFlexibleArray` | error (ISO only) | `ISO C90 does not support flexible array members` |
| PC0601 | `pedantic-unnamed-no-instances` | `PedanticUnnamedNoInstances` | error (ISO only) | `unnamed struct/union that defines no instances` |
| PC0602 | `pedantic-useless-type-name` | `PedanticUselessTypeName` | error (ISO only) | `useless type name in empty declaration` |
| PC0603 | `specifier-in-empty-declaration` | `SpecifierInEmptyDeclaration(string)` | error | `'inline' in empty declaration` |
| PC0604 | `storage-in-file-scope-empty` | `StorageInFileScopeEmpty(string)` | error | `'auto' in file-scope empty declaration` |
| PC0605 | `pedantic-empty-declaration` | `PedanticEmptyDeclaration` | error (ISO only) | `empty declaration` |
| PC0701 | `different-kind-of-symbol` | `DifferentKindOfSymbol(string)` | error | `'x' redeclared as different kind of symbol` |
| PC0702 | `enumerator-redeclared` | `EnumeratorRedeclared(string)` | error | `redeclaration of enumerator 'A'` |
| PC0703 | `pedantic-typedef-redefined` | `PedanticTypedefRedefined(string)` | error (ISO only) | `redefinition of typedef 'T'` |
| PC0704 | `static-follows-non-static` | `StaticFollowsNonStatic(string)` | error | `static declaration of 'x' follows non-static declaration` |
| PC0705 | `non-static-follows-static` | `NonStaticFollowsStatic(string)` | error | `non-static declaration of 'x' follows static declaration` |
| PC0706 | `redefinition` | `Redefinition(string)` | error | `redefinition of 'x'` |
| PC0707 | `no-linkage-redeclared` | `NoLinkageRedeclared(string)` | error | `redeclaration of 'x' with no linkage` |
| PC0708 | `extern-follows-no-linkage` | `ExternFollowsNoLinkage(string)` | error | `extern declaration of 'x' follows declaration with no linkage` |
| PC0709 | `no-linkage-follows-extern` | `NoLinkageFollowsExtern(string)` | error | `declaration of 'x' with no linkage follows extern declaration` |
| PC0710 | `nested-function-never-defined` | `NestedFunctionNeverDefined(string)` | error | `nested function 'g' declared but never defined` |
| PC0711 | `wrong-kind-of-tag` | `WrongKindOfTag(string)` | error | `'s' defined as wrong kind of tag` |
| PC0712 | `tag-redefined` | `TagRedefined(string, string)` | error | `redefinition of 'struct s'` |
| PC0713 | `enum-redeclared` | `EnumRedeclared(string)` | error | `redeclaration of 'enum e'` |
| PC0801 | `break-outside` | `BreakOutside` | error | `break statement not within loop or switch` |
| PC0802 | `continue-outside` | `ContinueOutside` | error | `continue statement not within a loop` |
| PC0803 | `case-outside` | `CaseOutside` | error | `case label not within a switch statement` |
| PC0804 | `default-outside` | `DefaultOutside` | error | `'default' label not within a switch statement` |
| PC0805 | `multiple-defaults` | `MultipleDefaults` | error | `multiple default labels in one switch` |
| PC0806 | `duplicate-label` | `DuplicateLabel(string)` | error | `duplicate label 'a'` |
| PC0807 | `undefined-label` | `UndefinedLabel(string)` | error | `label 'a' used but not defined` |
| PC0808 | `jump-into-statement-expression` | `JumpIntoStatementExpression` | error | `jump into statement expression` |
| PC0809 | `switch-into-statement-expression` | `SwitchIntoStatementExpression` | error | `switch jumps into statement expression` |
| PC0810 | `non-variable-in-for-loop` | `NonVariableInForLoop(string)` | error | `declaration of non-variable 'T' in 'for' loop initial declaration` |
| PC0811 | `tag-in-for-loop` | `TagInForLoop(string)` | error | `'struct s' declared in 'for' loop initial declaration` |
| PC0901 | `duplicate-case` | `DuplicateCase(int)` | warning | `duplicate case value` |
| PC0902 | `overlapping-case` | `OverlappingCase(int, int)` | warning | `duplicate (or overlapping) case value` |
| PC0903 | `case-not-integer` | `CaseNotInteger` | warning | `case label does not reduce to an integer constant` |
| PC0904 | `array-size-not-integer` | `ArraySizeNotInteger(Option<string>)` | warning | `size of array 'a' has non-integer type` |
| PC0905 | `array-size-negative` | `ArraySizeNegative(Option<string>)` | warning | `size of array 'a' is negative` |
| PC0906 | `pedantic-zero-size-array` | `PedanticZeroSizeArray(Option<string>)` | warning (ISO only) | `ISO C forbids zero-size array 'a'` |
| PC0907 | `bit-field-not-integer` | `BitFieldNotInteger(string)` | warning | `bit-field 'a' width not an integer constant` |
| PC0908 | `bit-field-negative` | `BitFieldNegative(string)` | warning | `negative width in bit-field 'a'` |
| PC0909 | `bit-field-zero` | `BitFieldZero(string)` | warning | `zero width for bit-field 'a'` |
| PC0910 | `bit-field-too-wide` | `BitFieldTooWide(string)` | warning | `width of 'a' exceeds its type` |
| PC0911 | `static-assert-failed` | `StaticAssertFailed(Option<string>)` | warning | `static assertion failed: "msg"` |
| PC0912 | `alignment-not-power-of-two` | `AlignmentNotPowerOfTwo(int)` | warning | `requested alignment '3' is not a positive power of 2` |
| PC0913 | `enumerator-not-integer` | `EnumeratorNotInteger(string)` | warning | `enumerator value for 'B' is not an integer constant` |

Reserved codes: none.

## Conventions

* **Modes.** polycparser's ISO dialects (`c89` ... `c23`) model `gcc -std=cXX -pedantic-errors`; the
  GNU dialects (`gnu89` ... `gnu23`) model plain `gcc -std=gnuXX`. Below, **all** means GCC errors
  in every `-std`, with or without `-pedantic-errors`. **ISO only** means GCC emits a pedantic
  warning (`pedwarn`), which `-pedantic-errors` makes an error: reported only in the ISO dialects.
* **Pedantic warnings are not reported in system headers** (linemarker flag 3), as in GCC. The
  ones GCC tags `[-Wpedantic]` / `[-Wlong-long]` / `[-Wimplicit-int]` are also silenced by
  `__extension__` before the declaration (the AST records it: `extension` on declarations,
  members and function definitions), and inside it. Untagged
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
| `duplicate 'static'` (the name of the specifier) | all | `static static int x;` (GCC: decl start) |
| `duplicate '_Thread_local' or '__thread'` | all | |
| `'__thread' before 'static'` / `'__thread' before 'extern'` | all | only the `__thread` spelling (`Storage.GnuThread` in the AST); `_Thread_local static` is fine |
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
| `duplicate 'short'` / `duplicate 'signed'` / `duplicate 'unsigned'` / `duplicate '_Complex'` | all | the standard spelling: the AST does not keep alternate ones, so `__signed__ __signed__` gives `duplicate 'signed'` where GCC says `duplicate '__signed__'` (`__complex__`: `'_Complex'`) |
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

## What carries over to C++ (examples/cpp17/cpp17.polyacc)

Most statement checks carry over unchanged (break/continue placement, case/default outside switch,
duplicate default and case values, duplicate and undefined labels, static assertions). The type
specifier combinations are the same in C++. Storage-class checks carry over with C++'s rules
(`auto` is not a storage class since C++11, `register` is removed in C++17, `thread_local` combines
with `static`/`extern`, `mutable` and member contexts are new). Redeclaration rules differ (C++ has
one definition rule, overloading, and no tentative definitions), so the scope checks would need to
be rewritten.
