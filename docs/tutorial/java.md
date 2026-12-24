# The tutorial in Java

The programs of the [tutorial](../tutorial.md), step by step, in Java. You need Java 21 or later.

Work in the directory where your `calc.polypact` is. To start somewhere in the middle, take the spec
from this directory: [`step5.polypact`](step5.polypact), say, is `calc.polypact` after step 5. The API
is described in the [reference](../reference/java.md).

## Step 1

<!-- copy docs/tutorial/step1.polypact calc.polypact -->

The parser is one class, `calc.Calc`, with everything in it.

```java file=Tokens.java
import calc.Calc;
import calc.Calc.*;

public class Tokens {
    public static void main(String[] args) {
        for (Token t : Calc.tokenize("12 345")) {
            System.out.println(t.loc() + " " + t.kind() + " \"" + t.text() + "\" " + t.value());
        }
    }
}
```

```console
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (4 states, 2 productions)
$ javac -d classes Tokens.java calc/Calc.java
$ java -cp classes Tokens
1:1-1:3 2 "12" 12
1:4-1:7 2 "345" 345
1:7-1:7 0 "" null
```

`kind` is a number. The class has a constant for each: `Calc.TOK_NUM` is 2.

## Step 2

<!-- copy docs/tutorial/step2.polypact calc.polypact -->

`parseProgram` throws a `ParseError` for an error in the input.

```java file=Calculate.java
import calc.Calc;

public class Calculate {
    public static void main(String[] args) {
        long value = Calc.parseProgram("1 + 2 * (3 - -4)");
        System.out.println(value);
    }
}
```

```console
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (20 states, 11 productions)
$ javac -d classes Calculate.java calc/Calc.java
$ java -cp classes Calculate
15
```

`int` is `long` in Java.

## Step 3

<!-- copy docs/tutorial/step3.polypact calc.polypact -->

A variant type such as `Expr` is a sealed interface with a record for each constructor, so a
`switch` needs no `default`. The last part of a record is its location.

```java file=Evaluate.java
import calc.Calc;
import calc.Calc.*;

public class Evaluate {
    static long evaluate(Expr e) {
        return switch (e) {
            case Expr.Num(long n, Loc loc) -> n;
            case Expr.Neg(Expr a, Loc loc) -> -evaluate(a);
            case Expr.Bin(Op op, Expr lhs, Expr rhs, Loc loc) -> {
                long a = evaluate(lhs), b = evaluate(rhs);
                yield switch (op) {
                    case ADD -> a + b;
                    case SUB -> a - b;
                    case MUL -> a * b;
                    case DIV -> a / b;
                };
            }
        };
    }

    public static void main(String[] args) {
        Expr tree = Calc.parseProgram("1 + 2 * 3");
        System.out.println(Calc.toSexp(tree));
        System.out.println(evaluate(tree));
    }
}
```

```console
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (20 states, 11 productions)
$ javac -d classes Evaluate.java calc/Calc.java
$ java -cp classes Evaluate
(Bin :op Add :lhs (Num 1) :rhs (Bin :op Mul :lhs (Num 2) :rhs (Num 3)))
7
```

## Step 4

The types have not changed, so the program of step 3 works with the new parser as it is.

## Step 5

<!-- copy docs/tutorial/step5.polypact calc.polypact -->

```java file=Interpret.java
import calc.Calc;
import calc.Calc.*;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.HashMap;

public class Interpret {
    static class CalcError extends RuntimeException {
        CalcError(Loc loc, String message) {
            super(loc.start() + ": " + message);
        }
    }

    static final HashMap<String, Long> names = new HashMap<>();

    static long evaluate(Expr e) {
        return switch (e) {
            case Expr.Num(long n, Loc loc) -> n;
            case Expr.Var(String x, Loc loc) -> {
                Long value = names.get(x);
                if (value == null) throw new CalcError(loc, x + " is not defined");
                yield value;
            }
            case Expr.Neg(Expr a, Loc loc) -> -evaluate(a);
            case Expr.Bin(Op op, Expr lhs, Expr rhs, Loc loc) -> {
                long a = evaluate(lhs), b = evaluate(rhs);
                if (op == Op.DIV && b == 0) throw new CalcError(loc, "division by zero");
                yield switch (op) {
                    case ADD -> a + b;
                    case SUB -> a - b;
                    case MUL -> a * b;
                    case DIV -> a / b;
                };
            }
        };
    }

    public static void main(String[] args) throws IOException {
        try {
            for (Stmt s : Calc.parseProgram(Files.readString(Path.of(args[0])))) {
                switch (s) {
                    case Stmt.Let(String x, Expr e, Loc loc) -> names.put(x, evaluate(e));
                    case Stmt.Print(Expr e, Loc loc) -> System.out.println(evaluate(e));
                }
            }
        } catch (CalcError error) {
            System.out.println(error.getMessage());
        }
    }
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
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (29 states, 15 productions)
$ javac -d classes Interpret.java calc/Calc.java
$ java -cp classes Interpret area.calc
52
4:7: division by zero
```

## Step 6

<!-- copy docs/tutorial/step6.polypact calc.polypact -->

```java file=Errors.java
import calc.Calc;
import calc.Calc.*;

public class Errors {
    public static void main(String[] args) {
        try {
            Calc.parseProgram("let x = ;");
        } catch (ParseError error) {
            SyntaxError e = error.errors().get(0);
            System.out.println(error.getMessage());
            System.out.println(e.loc().start().line() + " " + e.loc().start().col());
            System.out.println(e.message());
            System.out.println("found: " + e.found());
            System.out.println("expected: " + String.join(", ", e.expected()));
        }
    }
}
```

```console
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (29 states, 15 productions)
$ javac -d classes Errors.java calc/Calc.java
$ java -cp classes Errors
1:9: expected an expression after `let ... =`, found ";"
1 9
expected an expression after `let ... =`, found ";"
found: ";"
expected: NUM, NAME, "-", "("
```

## Step 7

<!-- copy docs/tutorial/step7.polypact calc.polypact -->

```java file=Recover.java
import calc.Calc;
import calc.Calc.*;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

public class Recover {
    public static void main(String[] args) throws IOException {
        String text = Files.readString(Path.of(args[0]));
        List<?> program;
        try {
            program = Calc.parseProgram(text);
        } catch (ParseError error) {
            for (SyntaxError e : error.errors()) {
                System.out.println(args[0] + ":" + e.loc().start() + ": " + e.message());
            }
            if (!error.hasValue()) {
                return;
            }
            program = (List<?>) error.value();
        }
        System.out.println(program.size() + " statements");
    }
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
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (31 states, 17 productions)
$ javac -d classes Recover.java calc/Calc.java
$ java -cp classes Recover wrong.calc
wrong.calc:2:1: expected ";" before "let" (repaired by inserting ";")
wrong.calc:2:13: expected an expression after `*`, found ";" (repaired by inserting an expression)
wrong.calc:3:13: expected ")" before ";"; "(" at 3:7 has no matching ")" (repaired by inserting ")")
4 statements
```

## Step 8

<!-- copy docs/tutorial/step8.polypact calc.polypact -->

In a spec with diagnostics, the options have the levels. The reports are added to the list that
`reports` sets, also if the parse succeeds.

```java file=Diagnose.java
import calc.Calc;
import calc.Calc.*;

import java.util.ArrayList;
import java.util.List;

public class Diagnose {
    static final String SOURCE = "let a = 2; print a + b; print a / 0;";

    public static void main(String[] args) {
        try {
            Calc.parseProgram(SOURCE);
        } catch (ParseError error) {
            for (Report r : error.diagnostics()) {
                System.out.println(r.loc().start() + ": " + r.level() + ": " + r.message());
                if (r.diagnostic().orElse(null) instanceof Diagnostic.UndefinedName d) {
                    System.out.println("  the name is " + d.f0());
                }
            }
            System.out.println(error.getMessage());
        }

        Levels levels = new Levels();
        levels.undefinedName = Level.WARNING;
        levels.divisionByZero = Level.NONE;
        List<Report> reports = new ArrayList<>();
        Calc.parseProgram(SOURCE, new ParseOptions().levels(levels).reports(reports));
        System.out.println(reports.size() + " report");
    }
}
```

```console
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (31 states, 17 productions)
$ javac -d classes Diagnose.java calc/Calc.java
$ java -cp classes Diagnose
1:22: error: `b` is not defined
  the name is b
1:31: warning: division by zero
1:22: `b` is not defined
1 report
```

## Step 9

<!-- copy docs/tutorial/step9.polypact calc.polypact -->

The options have the features too.

```java file=FeaturesExample.java
import calc.Calc;
import calc.Calc.*;

import java.util.List;

public class FeaturesExample {
    public static void main(String[] args) {
        Features features = new Features().withPower(true).withComments(Comments.SLASHES);
        List<Stmt> program = Calc.parseProgram("print 2 ** 10;  // 1024", new ParseOptions().features(features));
        System.out.println(Calc.toSexp(program));
    }
}
```

```console
$ polypact build calc.polypact --target java
wrote ./calc/Calc.java (64 states in 2 tables, 18 productions)
$ javac -d classes FeaturesExample.java calc/Calc.java
$ java -cp classes FeaturesExample
[(Print (Bin :op Pow :lhs (Num 2) :rhs (Num 10)))]
```
