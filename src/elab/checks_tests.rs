//! Tests of the checks that Pact's guarantees rest on: `match` is exhaustive exactly when no value
//! is left over (compared with trying every small value), recursion is accepted exactly when it is
//! structural (compared with the definition in docs/DESIGN.md §3.5), and rule types are inferred.

use super::exhaust::analyze;
use super::texpr::TPat;
use super::types::{Payload, Ty, TypeKind, TypeTable, Unifier};
use crate::check;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }
}

// ---------------- Exhaustiveness ----------------

/// Values of a type to the given depth, as patterns without variables. `Wild` stands for "some
/// value deeper than that": no pattern of a smaller depth looks inside it.
fn values(types: &TypeTable, ty: &Ty, depth: usize) -> Vec<TPat> {
    if depth == 0 {
        return vec![TPat::Wild];
    }
    let product = |tys: &[Ty]| {
        tys.iter().fold(vec![vec![]], |rows: Vec<Vec<TPat>>, t| {
            let vs = values(types, t, depth - 1);
            rows.iter().flat_map(|r| vs.iter().map(move |v| [&r[..], std::slice::from_ref(v)].concat())).collect()
        })
    };
    match ty {
        // The patterns below use 0 and 1
        Ty::Int => (0..3).map(TPat::Int).collect(),
        Ty::String => ["a", "b", "other"].map(|s| TPat::Str(s.into())).to_vec(),
        Ty::Bool => vec![TPat::Bool(false), TPat::Bool(true)],
        Ty::Unit => vec![TPat::Unit],
        Ty::Tuple(ts) => product(ts).into_iter().map(TPat::Tuple).collect(),
        Ty::List(t) => {
            let cells = product(&[(**t).clone(), ty.clone()]).into_iter().map(|mut c| {
                let tail = c.pop().unwrap();
                TPat::Cons(Box::new(c.pop().unwrap()), Box::new(tail))
            });
            std::iter::once(TPat::Nil).chain(cells).collect()
        }
        Ty::Option(t) => std::iter::once(TPat::None).chain(values(types, t, depth - 1).into_iter().map(|v| TPat::Some(Box::new(v)))).collect(),
        Ty::Named(id) => match &types.get(*id).kind {
            TypeKind::Variant(cs) => (0..cs.len())
                .flat_map(|ctor| product(&cs[ctor].payload.tys()).into_iter().map(move |args| TPat::Ctor { ty: *id, ctor, args }))
                .collect(),
            TypeKind::Record(fs) => {
                product(&Payload::Record(fs.clone()).tys()).into_iter().map(|fields| TPat::Record { ty: *id, fields }).collect()
            }
            TypeKind::Pending => unreachable!(),
        },
        _ => unreachable!(),
    }
}

fn matches(p: &TPat, v: &TPat) -> bool {
    let all = |ps: &[TPat], vs: &[TPat]| ps.iter().zip(vs).all(|(p, v)| matches(p, v));
    match (p, v) {
        (TPat::Wild | TPat::Var(_), _) => true,
        (TPat::As(_, p), v) => matches(p, v),
        (_, TPat::Wild) => panic!("a pattern deeper than the values"),
        (TPat::Tuple(ps), TPat::Tuple(vs)) | (TPat::Record { fields: ps, .. }, TPat::Record { fields: vs, .. }) => all(ps, vs),
        (TPat::Ctor { ctor: a, args: ps, .. }, TPat::Ctor { ctor: b, args: vs, .. }) => a == b && all(ps, vs),
        (TPat::Cons(h, t), TPat::Cons(vh, vt)) => matches(h, vh) && matches(t, vt),
        (TPat::Some(p), TPat::Some(v)) => matches(p, v),
        (p, v) => p == v,
    }
}

/// A random pattern: a value of that depth with holes
fn pattern(types: &TypeTable, ty: &Ty, depth: usize, rng: &mut Rng) -> TPat {
    let k = rng.below(10);
    if depth == 0 || k < 3 {
        return if k == 0 { TPat::Var("x".into()) } else { TPat::Wild };
    }
    if k == 3 {
        return TPat::As("x".into(), Box::new(pattern(types, ty, depth - 1, rng)));
    }
    let mut sub = |tys: &[Ty]| -> Vec<TPat> { tys.iter().map(|t| pattern(types, t, depth - 1, rng)).collect() };
    match ty {
        Ty::Int => TPat::Int(rng.below(2) as i64),
        Ty::String => TPat::Str(["a", "b"][rng.below(2)].into()),
        Ty::Bool => TPat::Bool(rng.below(2) == 0),
        Ty::Unit => TPat::Unit,
        Ty::Tuple(ts) => TPat::Tuple(sub(ts)),
        Ty::List(_) | Ty::Option(_) if k < 6 => {
            if let Ty::List(_) = ty {
                TPat::Nil
            } else {
                TPat::None
            }
        }
        Ty::List(t) => {
            let mut c = sub(&[(**t).clone(), ty.clone()]);
            let tail = c.pop().unwrap();
            TPat::Cons(Box::new(c.pop().unwrap()), Box::new(tail))
        }
        Ty::Option(t) => TPat::Some(Box::new(sub(&[(**t).clone()]).remove(0))),
        Ty::Named(id) => match &types.get(*id).kind {
            TypeKind::Variant(cs) => {
                let ctor = rng.below(cs.len());
                TPat::Ctor { ty: *id, ctor, args: cs[ctor].payload.tys().iter().map(|t| pattern(types, t, depth - 1, rng)).collect() }
            }
            TypeKind::Record(fs) => TPat::Record { ty: *id, fields: fs.iter().map(|f| pattern(types, &f.ty, depth - 1, rng)).collect() },
            TypeKind::Pending => unreachable!(),
        },
        _ => unreachable!(),
    }
}

/// `analyze` against the definition: an arm is redundant when every value it matches is matched
/// by an earlier arm without a guard, and a value is missing when none of those match it.
#[test]
fn exhaustiveness_is_exact() {
    let out = check(
        "t",
        "grammar T\ntype Color = Red | Green | Blue\ntype Shape = Dot | Circle(Color, bool) | Rect { w: int, inner: Option<Shape> }\n\
         type Point = { on: bool, color: Color }\ntoken X\nstart s\nrule s = | X { () }\n",
    );
    let types = &out.checked.unwrap().types;
    let named = |n: &str| Ty::Named(types.by_name[n]);
    let tys = [
        Ty::Bool,
        Ty::Int,
        Ty::String,
        named("Color"),
        named("Shape"),
        named("Point"),
        Ty::list(Ty::Bool),
        Ty::list(Ty::list(Ty::Unit)),
        Ty::option(Ty::option(named("Color"))),
        Ty::Tuple(vec![Ty::Bool, named("Color")]),
        Ty::Tuple(vec![Ty::list(Ty::Unit), Ty::list(Ty::Unit), Ty::Bool]),
        Ty::Tuple(vec![named("Shape"), Ty::Int]),
    ];
    let mut rng = Rng(7);
    let (mut complete, mut incomplete, mut unreachable) = (0, 0, 0);
    for round in 0..6000 {
        let ty = &tys[round % tys.len()];
        let arms: Vec<TPat> = (0..1 + rng.below(6)).map(|_| pattern(types, ty, 3, &mut rng)).collect();
        let guarded: Vec<bool> = arms.iter().map(|_| rng.below(5) == 0).collect();
        let vals = values(types, ty, 4);
        let covered = |v: &TPat, n: usize| (0..n).any(|i| !guarded[i] && matches(&arms[i], v));
        let redundant: Vec<usize> = (0..arms.len()).filter(|&i| !vals.iter().any(|v| matches(&arms[i], v) && !covered(v, i))).collect();
        let missing = vals.iter().any(|v| !covered(v, arms.len()));
        let got = analyze(types, ty, &arms, &guarded);
        assert_eq!((got.missing.is_some(), &got.redundant), (missing, &redundant), "{}: {:?} {:?}", types.show(ty), arms, guarded);
        complete += !missing as usize;
        incomplete += missing as usize;
        unreachable += !redundant.is_empty() as usize;
    }
    println!("{} exhaustive, {} not, {} with an unreachable arm", complete, incomplete, unreachable);
    assert!(complete > 1000 && incomplete > 1000 && unreachable > 1000);
}

/// The example of a missing value, as the message shows it
#[test]
fn missing_values() {
    for (ty, arms, missing) in [
        ("List<int>", "[] -> 0 | [_] -> 1", "[_, _, ..]"),
        ("List<int>", "[] -> 0 | [0, ..] -> 1", "[_, ..]"),
        ("Option<bool>", "None -> 0 | Some(true) -> 1", "Some(false)"),
        ("(bool, bool)", "(true, _) -> 0 | (_, true) -> 1", "(false, false)"),
        ("E", "A -> 0 | B(None) -> 1 | C { x: 1, .. } -> 2", "B(Some(_))"),
        ("E", "A -> 0 | B(_) -> 1 | C { y: true, .. } -> 2", "C { y: false, .. }"),
        ("bool", "true if 1 == 1 -> 0 | false -> 1", "true"),
    ] {
        let src = format!(
            "grammar T\ntype E = A | B(Option<int>) | C {{ x: int, y: bool }}\ntoken X\nstart s\nfn f(v: {}) -> int = match v with | {}\nrule s = | X {{ () }}\n",
            ty, arms
        );
        let out = check("t", &src);
        let d = out.diags.items.iter().find(|d| d.message == "this `match` is not exhaustive").expect(arms);
        let texts: Vec<&str> = d.labels.iter().map(|l| l.1.as_str()).chain(d.notes.iter().map(|n| n.as_str())).collect();
        assert!(texts.iter().any(|m| m.contains(&format!("`{}`", missing))), "{}: {:?}", arms, texts);
    }
}

// ---------------- Structural recursion ----------------

/// Random functions on lists. Each matches the tuple of its parameters, and calls others with
/// parameters, their tails, tails of tails and new lists. They must be accepted exactly when
/// some choice of one parameter per function decreases in every call within a cycle.
#[test]
fn recursion_is_accepted_iff_structural() {
    /// An argument: (parameter, whether it is a part of it), or a new list
    type Arg = Option<(usize, bool)>;
    let mut rng = Rng(3);
    let (mut accepted, mut rejected) = (0, 0);
    for _ in 0..3000 {
        let n = 1 + rng.below(3);
        let params: Vec<usize> = (0..n).map(|_| 1 + rng.below(3)).collect();
        let mut calls: Vec<(usize, usize, Vec<Arg>)> = Vec::new();
        let mut src = String::from("grammar T\ntoken X\nstart s\nrule s = | X { () }\n");
        for (f, &ps) in params.iter().enumerate() {
            let mut body = Vec::new();
            for _ in 0..rng.below(3) {
                let g = rng.below(n);
                let args: Vec<Arg> = (0..params[g])
                    .map(|j| match rng.below(8) {
                        0 => None,
                        1 | 2 => Some((rng.below(ps), false)),
                        3 => Some((rng.below(ps), true)),
                        _ => Some((j.min(ps - 1), true)),
                    })
                    .collect();
                let text: Vec<String> = args
                    .iter()
                    .map(|a| match a {
                        None => "[1]".into(),
                        Some((i, false)) => format!("p{}", i),
                        Some((i, true)) => ["r", "q"][rng.below(2)].to_string() + &i.to_string(),
                    })
                    .collect();
                body.push(format!("f{}({})", g, text.join(", ")));
                calls.push((f, g, args));
            }
            let each = |s: &dyn Fn(usize) -> String| (0..ps).map(s).collect::<Vec<_>>().join(", ");
            body.push("1".into());
            // `[_, _, ..q] @ r`-like nesting: r is the tail, q the tail's tail
            let (vars, pats) = (each(&|i| format!("p{}", i)), each(&|i| format!("[_, ..r{} @ [_, ..q{}]]", i, i)));
            let (vars, pats) = if ps == 1 { (vars, pats) } else { (format!("({})", vars), format!("({})", pats)) };
            let decl = each(&|i| format!("p{}: List<int>", i));
            src += &format!("fn f{}({}) -> int = match {} with | {} -> {} | _ -> 0\n", f, decl, vars, pats, body.join(" + "));
        }
        // Reachability, then every choice
        let mut reach = vec![vec![false; n]; n];
        for _ in 0..=n {
            for (f, g, _) in &calls {
                reach[*f][*g] = true;
                let on = reach[*g].clone();
                reach[*f].iter_mut().zip(on).for_each(|(r, x)| *r |= x);
            }
        }
        let within: Vec<_> = calls.iter().filter(|(f, g, _)| reach[*g][*f]).collect();
        let structural = (0..27).map(|c| [c % 3, c / 3 % 3, c / 9]).any(|d| {
            (0..n).all(|f| d[f] < params[f]) && within.iter().all(|(f, g, args)| args[d[*g]] == Some((d[*f], true)))
        });
        let out = check("t", &src);
        let other = out.diags.items.iter().find(|d| d.severity == crate::diag::Severity::Error && !d.message.contains("structural"));
        assert!(other.is_none(), "{:?} in\n{}", other.map(|d| &d.message), src);
        assert_eq!(!out.diags.has_errors(), structural, "{}", src);
        if !within.is_empty() {
            accepted += structural as usize;
            rejected += !structural as usize;
        }
    }
    println!("{} recursive programs accepted, {} rejected", accepted, rejected);
    assert!(accepted > 300 && rejected > 300);
}

/// Long cycles in which each function has several candidates: a wrong choice must be given up as soon
/// as a call contradicts it, whatever the order of the declarations.
#[test]
fn long_cycles() {
    let cycle = |n: usize, step: usize, swaps: usize| {
        let mut src = String::from("grammar T\ntoken X\nstart s\nrule s = | X { () }\n");
        for k in 0..n {
            let j = k * step % n;
            let args = if j < swaps { "y, x" } else { "x, y" };
            src += &format!("fn f{}(a: List<int>, b: List<int>) -> int = match (a, b) with | ([_, ..x], [_, ..y]) -> f{}({}) | _ -> 0\n", j, (j + 1) % n, args);
        }
        check("t", &src)
    };
    for step in [1, 7, 27] {
        // With an even number of swaps a cycle keeps each list at its place
        for swaps in [0, 2, 10] {
            assert!(!cycle(40, step, swaps).diags.has_errors(), "{} {}", step, swaps);
        }
        // With an odd number no parameter gets smaller each time round
        let out = cycle(40, step, 1);
        assert!(out.diags.items.iter().any(|d| d.message.contains("is not structural")), "{}", step);
    }
}

// ---------------- Inference ----------------

/// The types of all rules, as `name: type`
fn rule_types(rules: &str) -> Result<Vec<String>, Vec<String>> {
    let src = format!(
        "grammar T\ntype E = Num(int) | Neg(E) | Block(List<E>)\ntype P = {{ x: int, y: Option<string> }}\n\
         token N(int) = /[0-9]+/\ntoken S(string) = /[a-z]+/\ntoken \",\" \"-\" \"(\" \")\"\nskip / /\nstart s\n{}",
        rules
    );
    let out = check("t", &src);
    match out.checked.filter(|_| !out.diags.has_errors()) {
        Some(c) => Ok(c.rules.iter().map(|r| format!("{}: {}", r.name, c.types.show(&r.ty))).collect()),
        None => Err(out.diags.items.iter().filter(|d| d.severity == crate::diag::Severity::Error).map(|d| d.message.clone()).collect()),
    }
}

#[test]
fn inferred_types() {
    for (rules, types) in [
        // From a token, a rule used before its definition, a unit
        ("rule s = | a=t { a }\nrule t = | n=N { n }", "s: int, t: int"),
        ("rule s = | \"-\" { () }", "s: ()"),
        // Recursive rules: from the alternative that knows
        ("rule s = | \"-\" e=s { Neg(e) } | n=N { Num(n) }", "s: E"),
        ("rule s = | xs=s \",\" n=N { [n, ..xs] } | \"-\" { [] }", "s: List<int>"),
        // An empty list, None: from the use in another rule
        ("rule s = | xs=t { Block(xs) }\nrule t = | \"-\" { [] }", "s: E, t: List<E>"),
        ("rule s = | n=N y=t { P { x: n, y: y } }\nrule t = | \"-\" { None }", "s: P, t: Option<string>"),
        ("rule s = | x=t \"-\" { x } | n=N { ([n], None) } | \"(\" { ([], Some(\"a\")) }\nrule t = | \",\" { ([], None) }",
            "s: (List<int>, Option<string>), t: (List<int>, Option<string>)"),
        // Two rules that know a half each, through a cycle
        ("rule s = | t=t { t } | n=N { ([n], []) }\nrule t = | \"-\" s=s { s } | a=S { ([], [a]) }",
            "s: (List<int>, List<string>), t: (List<int>, List<string>)"),
        // Macros
        ("rule s = | xs=separated_list(\",\", t) o=option(S) { (xs, o) }\nrule t = | \"-\" n=N { n }", "s: (List<int>, Option<string>), t: int"),
        ("rule s = | xs=list(t) { xs }\nrule t = | \"(\" xs=list(N) \")\" { xs }", "s: List<List<int>>, t: List<int>"),
        // `++` on lists or strings, whichever its operands turn out to be
        ("rule s = | a=t \"-\" b=t { a ++ b }\nrule t = | a=S { a }", "s: string, t: string"),
        ("rule s = | a=t \"-\" b=t { a ++ b }\nrule t = | a=N { [a] }", "s: List<int>, t: List<int>"),
        // Comparison, `if`, `match`, `let`
        ("rule s = | a=N b=N { if a < b then Some(a) else None }", "s: Option<int>"),
        ("rule s = | a=option(N) { match a with | Some(n) -> n | None -> 0 }", "s: int"),
        ("rule s = | a=N { let (x, y) = (a, [a]) in y ++ [x] }", "s: List<int>"),
    ] {
        assert_eq!(rule_types(rules).map(|t| t.join(", ")), Ok(types.to_string()), "{}", rules);
    }
}

#[test]
fn rejected_types() {
    for (rules, message) in [
        ("rule s = | n=N { n } | a=S { a }", "int"),
        ("rule s = | xs=t n=N { [n, ..xs] } | xs=t a=S \"-\" { xs ++ [1] }\nrule t = | a=S { [a] }", "string"),
        ("rule s = | t=t { 1 }\nrule t = | \"-\" { [] }", "cannot infer the result type of rule `t` (`List<_>`)"),
        // A type that would contain itself
        ("rule s = | \"-\" x=s { [x] } | \",\" { [] }", "List<"),
        ("rule s = | xs=s \",\" ys=s { [xs, ..ys] } | \"-\" { [] }", ""),
        ("rule s = | a=t b=t { if a == b then 1 else 2 }\nrule t = | n=N { Num(n) }", "`==`"),
        // Checked once the type is known, also when it is known only after the match
        ("rule s = | t=t { match t with | None -> 1 } | t=t \"-\" { match t with | Some(n) -> n + 1 | _ -> 0 }\nrule t = | \"-\" { None }", "not exhaustive"),
    ] {
        let errors = rule_types(rules).expect_err(rules);
        assert!(errors.iter().any(|m| m.contains(message)), "{}: {:?}", rules, errors);
    }
}

/// Unification finds the most general unifier: against the definition, on random types.
#[test]
fn unification() {
    fn random(rng: &mut Rng, vars: &[Ty], depth: usize) -> Ty {
        match rng.below(if depth == 0 { 5 } else { 9 }) {
            0..=2 => vars[rng.below(vars.len())].clone(),
            3 => Ty::Int,
            4 => Ty::Bool,
            5 => Ty::list(random(rng, vars, depth - 1)),
            6 => Ty::option(random(rng, vars, depth - 1)),
            7 => Ty::Map(Box::new(random(rng, vars, depth - 1)), Box::new(random(rng, vars, depth - 1))),
            _ => Ty::Tuple(vec![random(rng, vars, depth - 1), random(rng, vars, depth - 1)]),
        }
    }
    let ground = [Ty::Int, Ty::Bool, Ty::list(Ty::Int), Ty::list(Ty::Bool), Ty::option(Ty::Int)];
    let mut rng = Rng(11);
    let (mut unified, mut failed) = (0, 0);
    for _ in 0..4000 {
        let mut u = Unifier::default();
        let vars: Vec<Ty> = (0..3).map(|_| u.fresh()).collect();
        let (a, b) = (random(&mut rng, &vars, 2), random(&mut rng, &vars, 2));
        // The ground instances on which a and b agree
        let agree = |u: &mut Unifier, i: usize| {
            for (v, k) in [1, 5, 25].iter().enumerate() {
                if u.unify(&vars[v], &ground[i / k % 5]).is_err() {
                    return false;
                }
            }
            u.zonk(&a) == u.zonk(&b)
        };
        let fresh = || {
            let mut u = Unifier::default();
            (0..3).for_each(|_| drop(u.fresh()));
            u
        };
        let solutions: Vec<usize> = (0..125).filter(|&i| agree(&mut fresh(), i)).collect();
        if u.unify(&a, &b).is_err() {
            failed += 1;
            assert!(solutions.is_empty(), "{:?} {:?}", a, b);
            continue;
        }
        unified += 1;
        assert_eq!(u.zonk(&a), u.zonk(&b));
        // Every solution is an instance of the unifier: nothing was decided without need
        for i in solutions {
            let mut u = fresh();
            assert!(u.unify(&a, &b).is_ok() && agree(&mut u, i), "{:?} {:?}", a, b);
        }
    }
    assert!(unified > 500 && failed > 500, "{} {}", unified, failed);
}
