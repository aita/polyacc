# The tutorial in Rust

The programs of the [tutorial](../tutorial.md), step by step, in Rust. You need Rust 2021. `rustc`
is enough: the parser uses no crates.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/rust.md).

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

The parser is a module, `calc`. What it makes lives in an `Arena`, which belongs to the caller.

```rust file=tokens.rs
mod calc;

fn main() {
    let arena = calc::Arena::new();
    for t in calc::tokenize(&arena, "12 345") {
        println!("{} {} {:?} {:?}", t.loc, t.kind, t.text, t.value.get::<i64>());
    }
}
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (4 states, 2 productions)
$ rustc --edition 2021 tokens.rs
$ ./tokens
1:1-1:3 2 "12" Some(12)
1:4-1:7 2 "345" Some(345)
1:7-1:7 0 "" None
```

`kind` is a number. The module has a constant for each: `calc::TOK_NUM` is 2.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

```rust file=calculate.rs
mod calc;

fn main() -> Result<(), calc::ParseError> {
    let arena = calc::Arena::new();
    let value = calc::parse_program(&arena, "1 + 2 * (3 - -4)").into_result()?;
    println!("{value}");
    Ok(())
}
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (20 states, 11 productions)
$ rustc --edition 2021 calculate.rs
$ ./calculate
15
```

`int` is `i64` in Rust.

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is a small handle, which can be copied. Its field `kind` is an enum
with the constructors.

```rust file=evaluate.rs
mod calc;

use calc::{Expr, ExprKind, Op};

fn evaluate(e: Expr) -> i64 {
    match e.kind {
        ExprKind::Num(n) => n,
        ExprKind::Neg(a) => -evaluate(a),
        ExprKind::Bin { op, lhs, rhs } => {
            let (a, b) = (evaluate(lhs), evaluate(rhs));
            match op {
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div => a / b,
            }
        }
    }
}

fn main() -> Result<(), calc::ParseError> {
    let arena = calc::Arena::new();
    let tree = calc::parse_program(&arena, "1 + 2 * 3").into_result()?;
    println!("{}", calc::to_sexp(&tree));
    println!("{}", evaluate(tree));
    Ok(())
}
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (20 states, 11 productions)
$ rustc --edition 2021 evaluate.rs
$ ./evaluate
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

The location is the field `loc`, next to `kind`.

```rust file=interpret.rs
mod calc;

use calc::{Expr, ExprKind, Op, Stmt, StmtKind};
use std::collections::HashMap;

fn evaluate(e: Expr, names: &HashMap<&str, i64>) -> Result<i64, String> {
    Ok(match e.kind {
        ExprKind::Num(n) => n,
        ExprKind::Var(x) => *names.get(x).ok_or_else(|| format!("{}: {} is not defined", e.loc.start, x))?,
        ExprKind::Neg(a) => -evaluate(a, names)?,
        ExprKind::Bin { op, lhs, rhs } => {
            let (a, b) = (evaluate(lhs, names)?, evaluate(rhs, names)?);
            match op {
                Op::Add => a + b,
                Op::Sub => a - b,
                Op::Mul => a * b,
                Op::Div if b == 0 => return Err(format!("{}: division by zero", e.loc.start)),
                Op::Div => a / b,
            }
        }
    })
}

fn run(program: &[Stmt]) -> Result<(), String> {
    let mut names = HashMap::new();
    for s in program {
        match s.kind {
            StmtKind::Let(x, e) => {
                let value = evaluate(e, &names)?;
                names.insert(x, value);
            }
            StmtKind::Print(e) => println!("{}", evaluate(e, &names)?),
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let text = std::fs::read_to_string(std::env::args().nth(1).unwrap())?;
    let arena = calc::Arena::new();
    let program = calc::parse_program(&arena, &text).into_result()?;
    if let Err(message) = run(program) {
        println!("{message}");
    }
    Ok(())
}
```

With `area.calc` from the tutorial:

```calc file=area.calc
let width = 4;            # a comment
let height = width * 3;
print width * (height + 1);
print height / (width - 4);
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (29 states, 15 productions)
$ rustc --edition 2021 interpret.rs
$ ./interpret area.calc
52
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```rust file=errors.rs
mod calc;

fn main() {
    let arena = calc::Arena::new();
    if let Err(e) = calc::parse_program(&arena, "let x = ;").into_result() {
        println!("{e}");
        let e = &e.errors[0];
        println!("{} {}", e.loc.start.line, e.loc.start.col);
        println!("{}", e.message);
        println!("found: {}", e.found);
        println!("expected: {}", e.expected.join(", "));
    }
}
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (29 states, 15 productions)
$ rustc --edition 2021 errors.rs
$ ./errors
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM, NAME, "-", "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```rust file=recover.rs
mod calc;

fn main() -> std::io::Result<()> {
    let name = std::env::args().nth(1).unwrap();
    let text = std::fs::read_to_string(&name)?;
    let arena = calc::Arena::new();
    let result = calc::parse_program(&arena, &text);
    for e in &result.errors {
        println!("{}:{}: {}", name, e.loc.start, e.message);
    }
    if let Some(program) = result.value {
        println!("{} statements", program.len());
    }
    Ok(())
}
```

With `wrong.calc` from the tutorial:

```calc file=wrong.calc
let a = 2
let b = a * ;
print (a + b;
print b;
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (31 states, 17 productions)
$ rustc --edition 2021 recover.rs
$ ./recover wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

The levels go in the options.

```rust file=diagnose.rs
mod calc;

use calc::{DiagnosticKind, Level, Levels, ParseOptions};

const SOURCE: &str = "let a = 2; print a + b; print a / 0;";

fn main() {
    let arena = calc::Arena::new();
    let result = calc::parse_program(&arena, SOURCE);
    for r in &result.diagnostics {
        println!("{}: {}: {}", r.loc.start, r.level, r.message);
        if let Some(DiagnosticKind::UndefinedName(name)) = r.diagnostic.map(|d| d.kind) {
            println!("  the name is {name}");
        }
    }
    println!("{}", result.ok());

    let levels = Levels { undefined_name: Some(Level::Warning), division_by_zero: Some(Level::None) };
    let result = ParseOptions { levels, ..Default::default() }.parse_program(&arena, SOURCE);
    println!("{} {}", result.diagnostics.len(), result.ok());
}
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (31 states, 17 productions)
$ rustc --edition 2021 diagnose.rs
$ ./diagnose
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
false
1 true
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

The features go in the options too.

```rust file=features.rs
mod calc;

use calc::{Comments, Features, ParseOptions};

fn main() -> Result<(), calc::ParseError> {
    let arena = calc::Arena::new();
    let features = Features { power: true, comments: Comments::Slashes };
    let options = ParseOptions { features, ..Default::default() };
    let program = options.parse_program(&arena, "print 2 ** 10;  // 1024").into_result()?;
    println!("{}", calc::to_sexp(&program));
    Ok(())
}
```

```console
$ polypact build calc.polypact --target rust
wrote ./calc.rs (64 states in 2 tables, 18 productions)
$ rustc --edition 2021 features.rs
$ ./features
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
