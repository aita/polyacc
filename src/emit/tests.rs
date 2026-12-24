//! What `nest`, `matching` and `moves` decide for small functions. That it is right is tested on
//! random programs, by running functions as they would be printed (`interp::machine::nested`).

use super::matching::{self, Step, Test};
use super::*;
use crate::ir::code::*;

const BASE: NestPolicy =
    NestPolicy { effects: EffectsInExpr::LeftToRight, int: IntModel::Wrap64, statement: |_| false, conditional: Conditional::Any, native: false, switch: |_| false, open_enums: false, max_depth: 16 };

/// The code of a spec with these declarations
fn code(decls: &str) -> Code {
    let src = format!("grammar T\ntype E = A | B | C\ntype V = N(int) | P(V, V) | Q\nextern f(int) -> int\n{}\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\nstart main\nrule main = | n=NUM -> n\n", decls);
    let (c, g) = crate::lower::tests::load(&src).unwrap_or_else(|e| panic!("{}", e));
    crate::lower::lower(&c, &g, false)
}

/// The variables of the first function that are printed in place
fn in_place(decls: &str, policy: NestPolicy) -> String {
    let code = code(decls);
    let plan = nest(&code, &code.funs[0], &policy);
    let vars = code.funs[0].vars.iter().enumerate().filter(|(k, _)| plan.place(VarId(*k as u32)) == Place::InPlace);
    vars.map(|(_, v)| v.name.as_str()).collect::<Vec<_>>().join(" ")
}

#[test]
fn effects_stay_in_order() {
    let one = NestPolicy { effects: EffectsInExpr::One, ..BASE };
    let none = NestPolicy { effects: EffectsInExpr::None, ..BASE };
    let right = "fn g(x: int) -> int = let a = f(1) in let b = f(2) in a - b";
    assert_eq!([in_place(right, BASE), in_place(right, one), in_place(right, none)], ["a b t", "b t", "t"]);
    let wrong = "fn g(x: int) -> int = let a = f(1) in let b = f(2) in b - a";
    assert_eq!([in_place(wrong, BASE), in_place(wrong, one), in_place(wrong, none)], ["b t", "b t", "t"]);
    // Not into a branch, but a value without effects goes there
    let branch = "fn g(x: int) -> int = let a = f(1) in let b = x * 2 in if x > 1 then a else b";
    assert_eq!(in_place(branch, BASE), "b t");
    // An overflow is an effect
    let sum = "fn g(x: int) -> int = let a = x + 1 in let b = f(2) in b - a";
    assert_eq!([in_place(sum, one), in_place(sum, NestPolicy { int: IntModel::Checked63, ..one })], ["a b t", "b t"]);
    assert_eq!(in_place(right, BASE.flat()), "");
}

#[test]
fn conditional_expressions() {
    let src = "fn g(x: int) -> int = (if x > 1 then x else 2) * 3";
    assert_eq!(in_place(src, BASE), "t t_2 t_3");
    // A chain that is too deep is a statement
    let chain = code("fn g(x: int) -> int = (if x > 1 then x else if x > 2 then 3 else if x > 4 then 5 else 6) * 3");
    let expressions = |max_depth: u8| {
        let plan = nest(&chain, &chain.funs[0], &NestPolicy { max_depth, ..BASE });
        (0..chain.funs[0].vars.len()).filter(|v| plan.is_expression(VarId(*v as u32))).count()
    };
    assert_eq!([expressions(16), expressions(3)], [1, 0]);
    let code = code(src);
    let statement = nest(&code, &code.funs[0], &NestPolicy { conditional: Conditional::No, ..BASE });
    assert!((0..code.funs[0].vars.len()).all(|v| !statement.is_expression(VarId(v as u32))));
}

#[test]
fn parallel_assignment() {
    let order = |args: &str| {
        let code = code(&format!("fn g(p: List<int>, x: int, y: int) -> int = match p with [] -> x - y | [z, ..rest] -> g(rest, {})", args));
        let f = &code.funs[0];
        let End::Match(m) = &f.body.end else { panic!() };
        let End::Again(xs) = &m.arms[1].body.end else { panic!() };
        let plan = nest(&code, f, &BASE);
        let name = |i: usize| f.vars[f.params[i].var.index()].name.clone();
        let show = |m: Move| match m {
            Move::Set(i, _) => format!("set {}", name(i)),
            Move::Hold(i, _) => format!("hold {}", name(i)),
            Move::Take(i) => format!("take {}", name(i)),
        };
        moves(f, &plan, xs).into_iter().map(show).collect::<Vec<_>>().join(", ")
    };
    assert_eq!(order("x + 1, y + x"), "set p, set y, set x");
    // `z` is read from `p`
    assert_eq!(order("y, x + z"), "hold x, set y, set p, take x");
}

#[test]
fn matches() {
    let arms = |decl: &str| {
        let code = code(decl);
        let End::Match(m) = &code.funs[0].body.end else { panic!("{}", crate::ir::text::code(&code)) };
        m.clone()
    };
    let m = arms("fn g(v: V) -> int = match v with N(1) -> 1 | P(N(x), _) -> x | N(x) -> x | P(P(_, _), N(y)) -> y | _ -> 0");
    let s = matching::switch(&m, |_| true).unwrap();
    let rows: Vec<Vec<usize>> = s.cases.iter().map(|(_, rows)| rows.iter().map(|r| r.arm).collect()).collect();
    assert_eq!((rows, s.default.iter().map(|r| r.arm).collect::<Vec<_>>()), (vec![vec![0, 2], vec![1, 3]], vec![4]));
    let chain = matching::chain(&m);
    // Two arms look at the first argument of `P`
    assert_eq!(chain.shared.iter().map(|p| p.steps.clone()).collect::<Vec<_>>(), [[Step::Arg { ty: s_type(&s), ctor: 1, arg: 0 }]]);
    // An arm for anything in the middle
    assert!(matching::switch(&arms("fn g(v: V, w: E) -> int = match (v, w) with (N(_), _) -> 1 | (_, A) -> 2 | (Q, _) -> 3 | _ -> 0"), |_| true).is_none());
}

/// The statements of the first function, with the variables they name
fn stms(decl: &str, policy: NestPolicy) -> String {
    use super::flow::{flow, Exit, Stm, Value};
    fn show(f: &Fun, b: &[Stm]) -> String {
        let name = |v: &VarId| &f.vars[v.index()].name;
        let one = |s: &Stm| match s {
            Stm::Let(v, _) | Stm::Choose(v, _) | Stm::Part(v, ..) => format!("{} =", name(v)),
            Stm::Declare(v) => format!("var {}", name(v)),
            Stm::Assign(v, Value::Op(_)) => format!("{} := op", name(v)),
            Stm::Assign(v, _) => format!("{} :=", name(v)),
            Stm::Do(_) => "do".into(),
            Stm::If(arms, other) => {
                format!("if {}{{{}}}", arms.iter().map(|(_, b)| format!("{{{}}} ", show(f, b))).collect::<String>(), show(f, other))
            }
            Stm::Switch { cases, default, .. } => {
                let bodies = cases.iter().map(|(_, b)| b).chain(default);
                format!("switch {}", bodies.map(|b| format!("{{{}}}", show(f, b))).collect::<Vec<_>>().join(" "))
            }
            Stm::Return(Some(Value::Op(_))) => "return op".into(),
            Stm::Return(_) => "return".into(),
            Stm::Unreachable => "never".into(),
            _ => "other".into(),
        };
        b.iter().map(one).collect::<Vec<_>>().join("; ")
    }
    let code = code(decl);
    let f = &code.funs[0];
    show(f, &flow(f, &nest(&code, f, &policy), &policy, Exit::Return, &|_| false))
}

#[test]
fn statements() {
    let c = crate::backend::c::POLICY;
    // The call has a statement of its own, and that is the assignment
    assert_eq!(stms("fn g(v: V) -> int = (match v with N(x) -> f(x) | P(_, _) -> 1 | Q -> 2) + 1", c), "var t_2; switch {t_2 := op} {t_2 :=} {t_2 :=}; return");
    assert_eq!(stms("fn g(x: int) -> int = f(x)", BASE.flat()), "return op");
    // One case to test for is no switch
    let two = "fn g(v: V) -> int = match v with N(x) if f(x) > 1 -> 1 | N(2) -> 2 | _ -> 3";
    assert!(!stms(two, c).contains("switch"), "{}", stms(two, c));
    // Nothing tests `b`, so it goes, with what only it reads; the call stays
    let unread = "fn g(x: int) -> int = let a = f(x) in let b = N(a * 2) in match (b, x) with (_, 1) | (N(_), 1) -> 1 | _ -> 2";
    assert_eq!(stms(unread, c.flat()), "do; if {return} {}; return");
}

fn s_type(s: &matching::Switch) -> usize {
    match s.cases[0].0[0] {
        Test::Ctor { ty, .. } => ty,
        _ => panic!(),
    }
}

#[test]
fn header_text() {
    assert_eq!(header("Calc")[0], "Generated by polypact from Calc. Do not edit.");
    // The file that it names
    assert!(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("LICENSE-GENERATED.md").exists());
}
