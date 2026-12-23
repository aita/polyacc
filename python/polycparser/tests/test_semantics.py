"""Regression tests of the semantic checks (polycparser.semantics), and their acceptance tests.

Each case is a snippet with the errors polycparser reports for it in each dialect, as
"line:col: message" ("syntax" when the grammar already rejects it). The snippets were run through
GCC 13 (`gcc -fsyntax-only -std=cXX -pedantic-errors` for the ISO dialects, `-std=gnuXX` for the
GNU ones): in every case listed in CASES, GCC rejects the snippet exactly in the dialects where
polycparser reports an error, except for GCC's pedantic errors on GNU extensions spelled with
reserved names (`_Thread_local` in C99, `_Complex` in C90, ...), which polycparser accepts on
purpose. KNOWN_MISSED lists what GCC rejects and polycparser does not (it needs types).
Messages are GCC's, with ASCII quotes; positions are those of the construct in error (GCC sometimes
reports the start of the declaration instead).

    POLYCPARSER_GCC=gcc python3 test_semantics.py   # also compare with GCC, and print differences
"""

from __future__ import annotations

import os
import subprocess

import polycparser

MODES = ("c89", "c99", "c11", "c17", "c23", "gnu89", "gnu99", "gnu17", "gnu23")


def errors(src: str, std: str) -> list[str]:
    try:
        polycparser.parse(src, std=std, filename="t.c", preprocess=False)
    except polycparser.CSemanticError as e:
        return [f"{d.line}:{d.col}: {d.message}" for d in e.diagnostics]
    except polycparser.CSyntaxError:
        return ["syntax"]
    return []


def gcc_rejects(gcc: str, src: str, std: str) -> bool:
    g = {"c23": "c2x", "gnu23": "gnu2x"}.get(std, std)
    args = [gcc, "-fsyntax-only", f"-std={g}", "-x", "c", "-"] + ([] if std.startswith("gnu") else ["-pedantic-errors"])
    return subprocess.run(args, input=src, capture_output=True, text=True).returncode != 0


# (snippet, {dialects: errors})
CASES: list[tuple[str, dict[str, list[str]]]] = [
    ('static extern int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:8: multiple storage classes in declaration specifiers'],
    }),
    ('static static int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:8: duplicate 'static'"],
    }),
    ('auto int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:10: file-scope declaration of 'x' specifies 'auto'"],
    }),
    ('register int x;', {
        'c89,c99,c11,c17,c23': ["1:14: file-scope declaration of 'x' specifies 'register'", "1:14: register name not specified for 'x'"],
        'gnu89,gnu99,gnu17,gnu23': ["1:14: register name not specified for 'x'"],
    }),
    ('void f(static int x);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:19: storage class specified for parameter 'x'"],
    }),
    ('typedef int f(void) { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:13: function definition declared 'typedef'"],
    }),
    ('void f(void) { _Thread_local int x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:34: function-scope 'x' implicitly auto and declared '_Thread_local'"],
    }),
    ('_Thread_local int f(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:19: invalid storage class for function 'f'"],
    }),
    ('void f(void) { for (static int i = 0;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:32: declaration of static variable 'i' in 'for' loop initial declaration"],
    }),
    ('inline int x;', {
        'c89': ['syntax'],
        'c99,c11,c17,c23': ["1:12: variable 'x' declared 'inline'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('_Noreturn int x;', {
        'c89,c99,c11,c17,c23': ["1:15: variable 'x' declared '_Noreturn'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('inline int main(void) { return 0; }', {
        'c89': ['syntax'],
        'c99,c11,c17,c23': ["1:12: cannot inline function 'main'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('long long long x;', {
        'c89': ["1:6: ISO C90 does not support 'long long'", "1:11: 'long long long' is too long for GCC"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:11: 'long long long' is too long for GCC"],
    }),
    ('short long x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:7: both 'long' and 'short' in declaration specifiers"],
    }),
    ('signed unsigned x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:8: both 'signed' and 'unsigned' in declaration specifiers"],
    }),
    ('int char x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:5: two or more data types in declaration specifiers'],
    }),
    ('_Complex x;', {
        'c89,c99,c11,c17,c23': ["1:1: ISO C does not support plain 'complex' meaning 'double complex'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('long long x;', {
        'c89': ["1:6: ISO C90 does not support 'long long'"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { break; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:16: break statement not within loop or switch'],
    }),
    ('void f(void) { continue; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:16: continue statement not within a loop'],
    }),
    ('void f(void) { case 1: ; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:16: case label not within a switch statement'],
    }),
    ('void f(int x) { switch (x) { default: ; default: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:41: multiple default labels in one switch'],
    }),
    ('void f(int x) { switch (x) { case 1: ; case 1: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:40: duplicate case value'],
    }),
    ('void f(void) { a: ; a: ; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:21: duplicate label 'a'"],
    }),
    ('void f(void) { goto a; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:16: label 'a' used but not defined"],
    }),
    ('void f(void) { a: int x; }', {
        'c89,c99,c11,c17': ['syntax'],
        'c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { a: }', {
        'c89,c99,c11,c17': ['syntax'],
        'c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int x {}', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:7: expected '=', ',', ';', 'asm' or '__attribute__' before '{' token"],
    }),
    ('_Thread_local static int x; static _Thread_local int y; extern _Thread_local int z; __thread static int w;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:94: '__thread' before 'static'"],
    }),
    ('typedef _Thread_local int T;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:9: '_Thread_local' used with 'typedef'"],
    }),
    ('__thread auto int x;', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ["1:1: '__thread' used with 'auto'", "1:19: file-scope declaration of 'x' specifies 'auto'"],
        'c23,gnu23': ["1:19: file-scope declaration of 'x' specifies 'auto'"],
    }),
    ('void f(void) { register _Thread_local int x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:25: '_Thread_local' used with 'register'"],
    }),
    ('void f(void) { static int f2(void); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:27: invalid storage class for function 'f2'"],
    }),
    ('void f(void) { auto int g(void); }', {
        'c89,c99,c11,c17,c23': ["1:25: invalid storage class for function 'g'", "1:25: nested function 'g' declared but never defined"],
        'gnu89,gnu99,gnu17,gnu23': ["1:25: nested function 'g' declared but never defined"],
    }),
    ('void f(void) { extern int g(void); register int h(void); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:49: invalid storage class for function 'h'"],
    }),
    ('register int f(void) { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:14: function definition declared 'register'"],
    }),
    ('auto int f(void) { return 0; }', {
        'c89,c99,c11,c17,c23': ["1:10: function definition declared 'auto'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('_Thread_local int f(void) { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:19: function definition declared '_Thread_local'"],
    }),
    ('void f(void) { for (extern int i;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:32: declaration of 'extern' variable 'i' in 'for' loop initial declaration"],
    }),
    ('void f(void) { for (typedef int T;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:16: declaration of non-variable 'T' in 'for' loop initial declaration"],
    }),
    ('void f(void) { for (register int i = 0;;) ; for (auto int j = 0;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { for (struct s { int a; } x;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:16: 'struct s' declared in 'for' loop initial declaration"],
    }),
    ('void f(void) { for (int g(void);;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:16: declaration of non-variable 'g' in 'for' loop initial declaration"],
    }),
    ('void f(void) { for (enum e { A } x;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:16: 'enum e' declared in 'for' loop initial declaration", "1:16: declaration of non-variable 'A' in 'for' loop initial declaration"],
    }),
    ('void f(void) { for (struct s *p;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:16: 'struct s' declared in 'for' loop initial declaration"],
    }),
    ('typedef inline int T;', {
        'c89': ['syntax'],
        'c99,c11,c17,c23': ["1:20: typedef 'T' declared 'inline'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(inline int x);', {
        'c89': ['syntax'],
        'c99,c11,c17,c23': ["1:19: parameter 'x' declared 'inline'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('inline struct s { int a; };', {
        'c89': ['syntax'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:1: 'inline' in empty declaration"],
    }),
    ('inline;', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ["1:1: 'inline' in empty declaration"],
    }),
    ('inline int f(void); _Noreturn void g(void); int (*inline p)(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['syntax'],
    }),
    ('static inline int main(void) { return 0; }', {
        'c89': ['syntax'],
        'c99,c11,c17,c23': ["1:19: cannot inline function 'main'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('inline int main();', {
        'c89': ['syntax'],
        'c99,c11,c17,c23': ["1:12: cannot inline function 'main'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int main(void) { inline int g(void); return 0; }', {
        'c89': ['syntax'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('short short x; signed signed y; unsigned unsigned z;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:7: duplicate 'short'", "1:23: duplicate 'signed'", "1:42: duplicate 'unsigned'"],
    }),
    ('long short x; char long y; long char z; short double w; long float v;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:6: both 'long' and 'short' in declaration specifiers", "1:20: both 'long' and 'char' in declaration specifiers", "1:33: both 'long' and 'char' in declaration specifiers", "1:47: both 'short' and 'double' in declaration specifiers", "1:62: both 'long' and 'float' in declaration specifiers"],
    }),
    ('signed float a; unsigned double b; signed _Bool c; unsigned void d;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:8: both 'signed' and 'float' in declaration specifiers", "1:26: both 'unsigned' and 'double' in declaration specifiers", "1:43: both 'signed' and '_Bool' in declaration specifiers", "1:61: both 'unsigned' and 'void' in declaration specifiers"],
    }),
    ('_Complex int x; _Complex char y; _Complex _Bool z; _Complex void w;', {
        'c89,c99,c11,c17,c23': ['1:1: ISO C does not support complex integer types', '1:17: ISO C does not support complex integer types', "1:34: ISO C does not support plain 'complex' meaning 'double complex'", "1:43: both 'complex' and '_Bool' in declaration specifiers", "1:52: ISO C does not support plain 'complex' meaning 'double complex'", "1:61: both 'complex' and 'void' in declaration specifiers"],
        'gnu89,gnu99,gnu17,gnu23': ["1:43: both 'complex' and '_Bool' in declaration specifiers", "1:61: both 'complex' and 'void' in declaration specifiers"],
    }),
    ('_Complex _Complex double x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:10: duplicate '_Complex'"],
    }),
    ('long long double x; long double long y;', {
        'c89': ["1:6: ISO C90 does not support 'long long'", "1:11: both 'long long' and 'double' in declaration specifiers", "1:33: both 'long long' and 'double' in declaration specifiers"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:11: both 'long long' and 'double' in declaration specifiers", "1:33: both 'long long' and 'double' in declaration specifiers"],
    }),
    ('struct s { int a; } int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:21: two or more data types in declaration specifiers'],
    }),
    ('typedef int T; T int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['syntax'],
    }),
    ('__auto_type int x = 1;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:13: two or more data types in declaration specifiers'],
    }),
    ('_Imaginary double x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:1: imaginary types are not supported', '1:12: two or more data types in declaration specifiers'],
    }),
    ('int __int128 x; long __int128 y; unsigned __int128 z;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:5: two or more data types in declaration specifiers', "1:22: both '__int128' and 'long' in declaration specifiers"],
    }),
    ('long _Float128 x; _Complex _Float128 y; unsigned _Float32 z;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:6: both 'long' and '_Float128' in declaration specifiers", "1:50: both 'unsigned' and '_Float32' in declaration specifiers"],
    }),
    ('signed _BitInt(4) x; unsigned _BitInt(4) y; long _BitInt(4) z;', {
        'c89,c99,c11,c17': ['syntax'],
        'c23,gnu89,gnu99,gnu17,gnu23': ["1:50: both 'long' and '_BitInt' in declaration specifiers"],
    }),
    ('void int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:6: two or more data types in declaration specifiers'],
    }),
    ('const const int x; volatile volatile int y;', {
        'c89': ["1:7: duplicate 'const' declaration specifier", "1:29: duplicate 'volatile' declaration specifier"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('const int const x;', {
        'c89': ["1:11: duplicate 'const' declaration specifier"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('extern _Thread_local int f(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:26: invalid storage class for function 'f'"],
    }),
    ('void g(void) { extern _Thread_local int f(void); static _Thread_local int x; extern __thread int y; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:41: invalid storage class for function 'f'"],
    }),
    ('register int f(void); auto int g(void);', {
        'c89,c99,c11,c17,c23': ["1:14: file-scope declaration of 'f' specifies 'register'", "1:14: invalid storage class for function 'f'", "1:32: file-scope declaration of 'g' specifies 'auto'"],
        'gnu89,gnu99,gnu17,gnu23': ["1:14: invalid storage class for function 'f'", "1:32: file-scope declaration of 'g' specifies 'auto'"],
    }),
    ('auto x = 1;', {
        'c89,gnu89': ["1:6: file-scope declaration of 'x' specifies 'auto'"],
        'c99,c11,c17,gnu99,gnu17': ['syntax'],
        'c23,gnu23': [],
    }),
    ('auto int x = 1;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:10: file-scope declaration of 'x' specifies 'auto'"],
    }),
    ('void f(void) { auto x = 1; auto int y = 2; static auto z = 3; }', {
        'c89,gnu89': ['1:44: multiple storage classes in declaration specifiers'],
        'c99,c11,c17,gnu99,gnu17': ['syntax'],
        'c23,gnu23': [],
    }),
    ('void f(void) { for (struct { int a; } x;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': [],
    }),
    ('struct s; void f(void) { for (struct s *p;;) ; }', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { for (struct t *p;;) ; } struct t;', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:16: 'struct t' declared in 'for' loop initial declaration"],
    }),
    ('void f(void, int);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:8: 'void' must be the only parameter"],
    }),
    ('void f(int, void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:13: 'void' must be the only parameter"],
    }),
    ('void f(const void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:8: 'void' as only parameter may not be qualified"],
    }),
    ('void f(void x);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void, ...);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:8: 'void' must be the only parameter"],
    }),
    ('void f(void *, void (*)(void));', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s { int a; int a; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:23: duplicate member 'a'"],
    }),
    ('struct s { int a; struct { int a; }; };', {
        'c89': ["1:18: duplicate member 'a'", "1:19: ISO C90 doesn't support unnamed structs/unions"],
        'c99': ["1:18: duplicate member 'a'", "1:19: ISO C99 doesn't support unnamed structs/unions"],
        'c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:18: duplicate member 'a'"],
    }),
    ('union u { int a; struct { int b; } c; int c; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:43: duplicate member 'c'"],
    }),
    ('void f(int a, int a);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:19: redefinition of parameter 'a'"],
    }),
    ('void f(int a, int b) {}', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s { int a : -1; int b : 0; int : 0; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:16: negative width in bit-field 'a'", "1:28: zero width for bit-field 'b'"],
    }),
    ('struct s { int a : 33; char b : 9; _Bool c : 2; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:16: width of 'a' exceeds its type", "1:29: width of 'b' exceeds its type", "1:42: width of 'c' exceeds its type"],
    }),
    ('_Static_assert(1 == 2, "no"); _Static_assert(0, "zero"); _Static_assert(1, "ok");', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:1: static assertion failed: "no"', '1:31: static assertion failed: "zero"'],
    }),
    ('int a[-1]; int b[0]; int c[1-2];', {
        'c89,c99,c11,c17,c23': ["1:5: size of array 'a' is negative", "1:16: ISO C forbids zero-size array 'b'", "1:26: size of array 'c' is negative"],
        'gnu89,gnu99,gnu17,gnu23': ["1:5: size of array 'a' is negative", "1:26: size of array 'c' is negative"],
    }),
    ('int f(void)(void); int g(void)[3]; int h[3](void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:5: 'f' declared as function returning a function", "1:24: 'g' declared as function returning an array", "1:40: declaration of 'h' as array of functions"],
    }),
    ('typedef int T = 1;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:13: typedef 'T' is initialized (use '__typeof__' instead)"],
    }),
    ('void f(void) { extern int x = 1; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:27: 'x' has both 'extern' and initializer"],
    }),
    ('extern int x = 1;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int f(void) = 0;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:5: function 'f' is initialized like a variable"],
    }),
    ('int f(a, b) int a; int c; { return 0; }', {
        'c89,gnu89,gnu99,gnu17,gnu23': ["1:24: declaration for parameter 'c' but no such parameter"],
        'c99,c11,c17': ["1:5: type of 'b' defaults to 'int'", "1:24: declaration for parameter 'c' but no such parameter"],
        'c23': ['syntax'],
    }),
    ('int f(int a) int a; { return 0; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17,gnu23': ['1:5: old-style parameter declarations in prototyped function definition'],
        'c23': ['syntax'],
    }),
    ('int f(a) static int a; { return 0; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17,gnu23': ["1:21: storage class specified for parameter 'a'"],
        'c23': ['syntax'],
    }),
    ('int f(a, b) int a; { return 0; }', {
        'c89,gnu89,gnu99,gnu17,gnu23': [],
        'c99,c11,c17': ["1:5: type of 'b' defaults to 'int'"],
        'c23': ['syntax'],
    }),
    ('int f(a) register int a; { return 0; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17,gnu23': [],
        'c23': ['syntax'],
    }),
    ('enum e { A, A };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:1: redeclaration of enumerator 'A'"],
    }),
    ('enum e { A = -1 }; enum f { B = 1.5 };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:33: enumerator value for 'B' is not an integer constant"],
    }),
    ('void f(int x) { switch (x) { case 1 ... 3: ; case 2: ; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ['1:46: duplicate case value'],
    }),
    ('void f(int x) { switch (x) { case 1: ({ case 2: ; }); } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ['1:41: switch jumps into statement expression'],
    }),
    ('void f(void) { __label__ a; a: ; { __label__ a; a: ; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { __label__ a; goto a; }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ["1:29: label 'a' used but not defined"],
    }),
    ('void f(void) { void *p = &&a; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:26: label 'a' used but not defined"],
    }),
    ('void f(void) { asm goto ("" :::: a); }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ["1:16: label 'a' used but not defined"],
    }),
    ('void f(void) { while (1) { void g(void) { break; } } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ['1:43: break statement not within loop or switch'],
    }),
    ('void f(void) { while (1) ({ break; }); }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { a: ; void g(void) { a: ; goto a; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(int x) { switch (x) { default: ; switch (x) { default: ; } } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ("void f(int x) { switch (x) { case 'a': ; case 97: ; } }", {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:42: duplicate case value'],
    }),
    ('void f(int x) { switch (x) { case 1+1: ; case 2: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:42: duplicate case value'],
    }),
    ('void f(unsigned x) { switch (x) { case -1: ; case 0xffffffff: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(long x) { switch (x) { case -1: ; case 0xffffffff: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(char x) { switch (x) { case 300: ; case 300: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:43: duplicate case value'],
    }),
    ('void f(char x) { switch (x) { case 0: ; case 256: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(int x) { switch (x) { case 1.0: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:30: case label does not reduce to an integer constant'],
    }),
    ('int x; int x = 1; int x = 2;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:23: redefinition of 'x'"],
    }),
    ('void f(int a) { int a; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:21: 'a' redeclared as different kind of symbol"],
    }),
    ('void f(int a) { extern int a; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:28: 'a' redeclared as different kind of symbol"],
    }),
    ('void f(int a) { { int a; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { int x; int x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:27: redeclaration of 'x' with no linkage"],
    }),
    ('void f(void) { int x; extern int x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:34: extern declaration of 'x' follows declaration with no linkage"],
    }),
    ('void f(void) { extern int x; extern int x; static int y; static int y; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:69: redeclaration of 'y' with no linkage"],
    }),
    ('void f(void) { typedef int T; typedef int T; }', {
        'c89,c99': ["1:43: redefinition of typedef 'T'"],
        'c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { int x; int x(void); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:27: 'x' redeclared as different kind of symbol"],
    }),
    ('typedef int T; int T;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:20: 'T' redeclared as different kind of symbol"],
    }),
    ('int x; int x(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:12: 'x' redeclared as different kind of symbol"],
    }),
    ('int f(void) { return 0; } int f(void) { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:31: redefinition of 'f'"],
    }),
    ('extern inline int f(void) { return 0; } int f(void) { return 0; }', {
        'c89': ['syntax'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('inline int f(void) { return 0; } int f(void) { return 0; }', {
        'c89': ['syntax'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('enum { A }; int A;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:17: 'A' redeclared as different kind of symbol"],
    }),
    ('void f(void) { enum { A }; int A; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:32: 'A' redeclared as different kind of symbol"],
    }),
    ('int f(void); int f(void) { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('_Alignas(8) int f(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:17: alignment specified for function 'f'"],
    }),
    ('void f(_Alignas(8) int x);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:24: alignment specified for parameter 'x'"],
    }),
    ('void f(void) { _Alignas(8) register int x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:41: alignment specified for 'register' object 'x'"],
    }),
    ('struct s { _Alignas(8) int a : 3; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:28: alignment specified for bit-field 'a'"],
    }),
    ('_Alignas(8) typedef int T;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:25: alignment specified for typedef 'T'"],
    }),
    ('_Alignas(3) int x; _Alignas(0) int y; _Alignas(16) int z;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:1: requested alignment '3' is not a positive power of 2"],
    }),
    ('int restrict x; int *restrict p; restrict int *q; void g(int restrict a[]);', {
        'c89,gnu89': ['syntax'],
        'c99,c11,c17,c23,gnu99,gnu17,gnu23': ["1:5: invalid use of 'restrict'", "1:34: invalid use of 'restrict'", "1:62: invalid use of 'restrict'"],
    }),
    ('int;', {
        'c89,c99,c11,c17,c23': ['1:1: useless type name in empty declaration'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('static int;', {
        'c89,c99,c11,c17,c23': ['1:1: useless type name in empty declaration'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('typedef int;', {
        'c89,c99,c11,c17,c23': ['1:1: useless type name in empty declaration'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('_Noreturn;', {
        'c89,gnu89,gnu99,gnu17,gnu23': ["1:1: '_Noreturn' in empty declaration"],
        'c99,c11,c17,c23': ['syntax'],
    }),
    ('_Alignas(8) struct s { int a; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('const;', {
        'c89': ['1:1: empty declaration'],
        'c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct { int a; };', {
        'c89,c99,c11,c17,c23': ['1:1: unnamed struct/union that defines no instances'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('static struct s { int a; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void x; extern void y; typedef void V;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { void x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:21: variable or field 'x' declared void"],
    }),
    ('constexpr int a = 1; static constexpr int b = 2; extern constexpr int c = 3; constexpr typedef int T;', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ["1:57: 'constexpr' used with 'extern'", "1:88: 'constexpr' used with 'typedef'"],
    }),
    ('void f(void) { register constexpr int a = 1; auto constexpr int b = 2; constexpr _Thread_local int c = 1; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ["1:46: 'auto' used with 'constexpr'", "1:82: '_Thread_local' used with 'constexpr'"],
    }),
    ('constexpr int f(void);', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ["1:15: 'constexpr' requires an initialized data declaration"],
    }),
    ('constexpr int x;', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ["1:15: 'constexpr' requires an initialized data declaration"],
    }),
    ('void f(int x) { switch (x) { case 3 ... 1: ; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(int x) { switch (x) { case 1 ... 3: ; case 3 ... 5: ; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ['1:46: duplicate (or overlapping) case value'],
    }),
    ('int main(void) { return 0; } static int main(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:41: static declaration of 'main' follows non-static declaration"],
    }),
    ('int a[] = {1}; int b[];', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { int b[]; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:20: array size missing in 'b'"],
    }),
    ('struct s { int a[]; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:16: flexible array member in a struct with no named members'],
    }),
    ('struct s { int a[]; int b; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:16: flexible array member not at end of struct'],
    }),
    ('struct s { int x; int a[]; };', {
        'c89': ['1:23: ISO C90 does not support flexible array members'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('union u { int x; int a[]; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:22: flexible array member in union'],
    }),
    ('static auto int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:1: multiple storage classes in declaration specifiers'],
    }),
    ('void f(void) { static auto int x; auto static int y; auto auto z = 1; auto extern int w; }', {
        'c89,gnu89': ['1:16: multiple storage classes in declaration specifiers', '1:40: multiple storage classes in declaration specifiers', "1:59: duplicate 'auto'", '1:76: multiple storage classes in declaration specifiers'],
        'c99,c11,c17,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ['1:16: multiple storage classes in declaration specifiers', '1:35: multiple storage classes in declaration specifiers', "1:59: duplicate 'auto'", '1:71: multiple storage classes in declaration specifiers'],
    }),
    ('void f(void) { auto int x; auto y = 1; register auto z = 1; }', {
        'c89,gnu89': ['1:40: multiple storage classes in declaration specifiers'],
        'c99,c11,c17,gnu99,gnu17': ['syntax'],
        'c23,gnu23': [],
    }),
    ('typedef auto x;', {
        'c89,c23,gnu89,gnu23': ['1:1: multiple storage classes in declaration specifiers'],
        'c99,c11,c17,gnu99,gnu17': ['syntax'],
    }),
    ('int f(a, a) { return 0; }', {
        'c89,gnu89,gnu99,gnu17,gnu23': ["1:5: multiple parameters named 'a'"],
        'c99,c11,c17': ["1:5: multiple parameters named 'a'", "1:5: type of 'a' defaults to 'int'"],
        'c23': ['syntax'],
    }),
    ('int f(a) int a; int a; { return 0; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17,gnu23': ["1:21: redefinition of parameter 'a'"],
        'c23': ['syntax'],
    }),
    ('int f(a, b);', {
        'c89,c99,c11,c17': ['1:5: parameter names (without types) in function declaration'],
        'c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { static int b[]; }', {
        'c89,c99,c11,c17,c23': ["1:27: array size missing in 'b'"],
        'gnu89,gnu99,gnu17,gnu23': ["1:27: storage size of 'b' isn't known"],
    }),
    ('void f(void) { extern int b[]; typedef int T[]; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s { void x; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:17: variable or field 'x' declared void"],
    }),
    ('struct s { int f(void); };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:16: field 'f' declared as a function"],
    }),
    ('struct s { int a : 1.5; }; int a[1.5];', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:16: bit-field 'a' width not an integer constant", "1:32: size of array 'a' has non-integer type"],
    }),
    ('struct s { int : -1; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:11: negative width in bit-field '<anonymous>'"],
    }),
    ('struct s { struct { int a; }; };', {
        'c89': ["1:12: ISO C90 doesn't support unnamed structs/unions"],
        'c99': ["1:12: ISO C99 doesn't support unnamed structs/unions"],
        'c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('_Noreturn int main(void) { while (1); }', {
        'c89,c99,c11,c17,c23': ["1:15: 'main' declared '_Noreturn'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(_Thread_local int x);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:26: storage class specified for parameter 'x'"],
    }),
    ('void f(_Noreturn int x);', {
        'c89,c99,c11,c17,c23': ["1:22: parameter 'x' declared '_Noreturn'"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { static int g(void) { return 0; } extern int h(void) { return 0; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ["1:27: invalid storage class for function 'g'", "1:60: nested function 'h' declared 'extern'"],
    }),
    ('void f(void) { auto int g(void); int g(void) { return 0; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { auto int g(void); { int g(void) { return 0; } } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ["1:25: nested function 'g' declared but never defined"],
    }),
    ('typedef int F(void); F f { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:26: expected '=', ',', ';', 'asm' or '__attribute__' before '{' token"],
    }),
    ('void f(void) { __thread int x; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:29: function-scope 'x' implicitly auto and declared '__thread'"],
    }),
    ('void f(void) { thread_local int x; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ["1:33: function-scope 'x' implicitly auto and declared '_Thread_local'"],
    }),
    ('typedef __thread int T; __thread typedef int U;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:9: '__thread' used with 'typedef'", "1:34: '__thread' used with 'typedef'"],
    }),
    ('_Thread_local _Thread_local int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:15: duplicate '_Thread_local' or '__thread'"],
    }),
    ('_Alignas(-1) int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:1: requested alignment '-1' is not a positive power of 2"],
    }),
    ('void f(int x) { switch (x) { case 1: break; default: break; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int x = 1; static int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:23: static declaration of 'x' follows non-static declaration"],
    }),
    ('static int y; int y;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:19: non-static declaration of 'y' follows static declaration"],
    }),
    ('static int z; extern int z;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int f(void); static int f(void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:25: static declaration of 'f' follows non-static declaration"],
    }),
    ('static int g(void); int g(void) { return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('extern int x; static int x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:26: static declaration of 'x' follows non-static declaration"],
    }),
    ('void f(int a) { typedef int a; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:29: 'a' redeclared as different kind of symbol"],
    }),
    ('_Static_assert(1, "a" "b"); _Static_assert(0, "a" "b");', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:29: static assertion failed: "ab"'],
    }),
    ('_Static_assert(0, "a\\n\\"b");', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ['1:1: static assertion failed: "a\\012\\"b"'],
    }),
    ('_Static_assert(0);', {
        'c89,c99,c11,c17': ['syntax'],
        'c23,gnu89,gnu99,gnu17,gnu23': ['1:1: static assertion failed'],
    }),
    ('struct s { int a; }; struct s { int b; };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:22: redefinition of 'struct s'"],
    }),
    ('union u { int a; }; struct u x;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:21: 'u' defined as wrong kind of tag"],
    }),
    ('void f(void) { goto a; { a: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { goto a; ({ a: 0; }); }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ['1:16: jump into statement expression'],
    }),
    ('void f(void) { int (*p)(int a, int a); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:36: redefinition of parameter 'a'"],
    }),
    ('static void f(void); void g(void) { extern void f(void); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('char c = sizeof(int long long long);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:31: 'long long long' is too long for GCC"],
    }),
    ('int x;\nvoid f(void)\n{\n  goto a;\n}', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["4:3: label 'a' used but not defined"],
    }),
    ('enum e { A }; enum e { B };', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:15: redeclaration of 'enum e'"],
    }),
    ('void f(void) { register int g(void) { return 0; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ["1:29: function definition declared 'register'"],
    }),
    ('struct s { struct { int a; }; int b; };', {
        'c89': ["1:12: ISO C90 doesn't support unnamed structs/unions"],
        'c99': ["1:12: ISO C99 doesn't support unnamed structs/unions"],
        'c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int f(a, b);', {
        'c89,c99,c11,c17': ['1:5: parameter names (without types) in function declaration'],
        'c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s { int x; int a[]; };', {
        'c89': ['1:23: ISO C90 does not support flexible array members'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('constexpr int f(void) { return 0; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17': ['syntax'],
        'c23,gnu23': ["1:15: 'constexpr' requires an initialized data declaration"],
    }),
    ('void f(void) { struct s { int a; }; { struct s { int b; }; } struct s { int c; }; }', {
        'c89': ['syntax'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:62: redefinition of 'struct s'"],
    }),
    ('void f(struct s { int a; } x); void g(struct s { int a; } y);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int f(struct s { int a; } x) { struct s y; return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s; union s;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:11: 's' defined as wrong kind of tag"],
    }),
    ('void f(int x) { switch (x) { case 1: ; case 2 ... 1: ; case 1 ... 2: ; } }', {
        'c89,c99,c11,c17,c23': ['syntax'],
        'gnu89,gnu99,gnu17,gnu23': ['1:56: duplicate (or overlapping) case value'],
    }),
    ('int a; static int a;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:19: static declaration of 'a' follows non-static declaration"],
    }),
    ('void f(void) { register void (*p)(void); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { static int a; static int b; static int a; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:55: redeclaration of 'a' with no linkage"],
    }),
    ('int main;', {
        'c89,c99,c11,c17,c23': ["1:5: 'main' is usually a function"],
        'gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(int x) { while (x) { switch (x) { case 1: continue; } } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(int x) { for (;;) { } do { break; } while (0); }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(int x) { switch (x) { case 1: { default: ; } case 2: ; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int (*p)(int, void);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': ["1:15: 'void' must be the only parameter"],
    }),
    ('typedef void V; void f(V);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { int x; { extern int x; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('static _Thread_local int a; extern __thread int b; static const volatile unsigned long long int c;', {
        'c89': ["1:88: ISO C90 does not support 'long long'"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('typedef int T; void f(T x, register int y) { T z = x; { int T = y; (void)T; } (void)z; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s { int a : 3; unsigned : 0; struct s *next; int tail[]; };', {
        'c89': ['1:57: ISO C90 does not support flexible array members'],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ("void f(int x) { for (;;) { switch (x) { case 1: case 2: continue; case 'a': break; default: break; } break; } }", {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int f(int x) { switch (x) { case 1: { int y = 2; return y; } case 2: switch (x) { case 1: return 1; default: return 2; } } a: if (x) goto a; return 0; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('static int g(void); int g(void) { return 0; } extern int h; int h = 1; int k; int k;', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { extern int x; extern int x; enum { A, B = A + 1 }; typedef int T; T t = B; (void)t; }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('_Static_assert(1 + 1 == 2, "math"); int arr[2 * 3 - 5];', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('long double ld; _Complex double cd; signed char sc; short int si; long long unsigned int llu; void (*fp)(void);', {
        'c89': ["1:72: ISO C90 does not support 'long long'"],
        'c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('struct s; struct s { int a; }; union u { int a; }; void f(struct s *p, union u *q);', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('void f(void) { struct s { int a; }; { struct s { int b; } y; (void)y; } }', {
        'c89,c99,c11,c17,c23,gnu89,gnu99,gnu17,gnu23': [],
    }),
    ('int f(a, b) int a; int b; { return a + b; }', {
        'c89,c99,c11,c17,gnu89,gnu99,gnu17,gnu23': [],
        'c23': ['syntax'],
    }),
]

# GCC rejects these (in every dialect, or those it does) and polycparser accepts them
KNOWN_MISSED = [  # (GCC folds -1 and 0xffffffff to the same unsigned value; the rest need types)
    'void f(unsigned x) { switch (x) { case -1: ; case 0xffffffff: ; } }',
    'extern inline int f(void) { return 0; } int f(void) { return 0; }',
    'inline int f(void) { return 0; } int f(void) { return 0; }',
    '_Alignas(8) struct s { int a; };',
]


def main() -> None:
    failures = []
    for src, expected in CASES:
        for modes, errs in expected.items():
            for std in modes.split(","):
                got = errors(src, std)
                if got != errs:
                    failures.append(f"{std}: {src!r}\n  expected {errs}\n  got      {got}")
    assert not failures, "\n".join(failures)
    for src in KNOWN_MISSED:
        assert errors(src, "gnu17") == [], src
    # The checks can be turned off
    assert polycparser.parse("void f(void) { break; }", preprocess=False, check=False)
    # Errors are located in the source files, through the preprocessor
    try:
        polycparser.parse('#include "h.h"\nvoid f(void) { continue; }\n', filename="m.c",
                          files={"h.h": "int a;\nauto int b;\n"})
    except polycparser.CSemanticError as e:
        assert [str(d) for d in e.diagnostics] == [
            "h.h:2:10: error: file-scope declaration of 'b' specifies 'auto'",
            "m.c:2:16: error: continue statement not within a loop",
        ], [str(d) for d in e.diagnostics]
        assert (e.file, e.line, e.col) == ("h.h", 2, 10)
        assert isinstance(e, polycparser.CSyntaxError)
    else:
        raise AssertionError("no error")
    # Pedantic errors are not reported in system headers (nor in the GNU dialects)
    sys_src = '# 1 "s.h" 1 3\n_Complex x;\n# 3 "t.c" 2\nint y;\n'
    assert errors(sys_src, "c11") == [] and errors("_Complex x;", "c11") != []
    # ... nor after __extension__ (GCC's -Wpedantic ones)
    assert errors("__extension__ long long x;", "c89") == [] and errors("long long x;", "c89") != []
    gcc = os.environ.get("POLYCPARSER_GCC")
    if gcc:
        for src, expected in CASES:
            for std in MODES:
                ours = errors(src, std) != []
                if ours != gcc_rejects(gcc, src, std):
                    print(f"differs from GCC in {std}: {src!r} (polycparser: {'error' if ours else 'ok'})")
    print("test_semantics: ok")


if __name__ == "__main__":
    main()
