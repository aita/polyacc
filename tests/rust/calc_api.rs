//! Rust API tests against the generated calc module (compiled with `rustc --test`). They also run
//! under Miri (`scripts/miri.sh rust_calc_api`).
mod calc;
use calc::*;

/// Values live in the arena, their text included; `Owned` values do without its lifetime.
#[test]
fn typed_result() {
    let arena = Arena::new();
    let p = parse_program(&arena, &String::from("def f(x, y) = x * 2; f(1 + 2, abc)")).into_result().unwrap();
    assert_eq!(p.defs.len(), 1);
    assert_eq!(p.defs[0].name, "f");
    assert_eq!(p.defs[0].params, &["x", "y"]);
    assert_eq!(p.defs[0].loc.to_string(), "1:1-1:21");
    let ExprKind::Call { fn_, args } = p.main.kind else { panic!("{:?}", p.main) };
    assert_eq!(fn_, "f");
    let ExprKind::Binop { op, lhs, .. } = args[0].kind else { panic!() };
    assert_eq!(op, Binop::Add);
    assert!(matches!(lhs.kind, ExprKind::Num(1)));
    assert_eq!(args[0].loc.to_string(), "1:24-1:29");
    // Handles are `Copy`; equality ignores locations
    let q = parse_program(&arena, "def f(x,y)=x*2;f(1+2,abc)").into_result().unwrap();
    assert_eq!(p.main, q.main);
    assert!(arena.allocated_bytes() > 0);
}

#[test]
fn errors() {
    let arena = Arena::new();
    let r = parse_program(&arena, "1 + * 2");
    assert!(!r.ok() && r.value.is_none() && r.errors.len() == 1);
    // A parser goes on to find more errors, unless it is told not to
    let many = "def f(= 1; 2 + $ )";
    let all = parse_program(&arena, many).into_result().unwrap_err();
    let one = ParseOptions { max_errors: 1, ..Default::default() }.parse_program(&arena, many).into_result().unwrap_err();
    assert_eq!((all.errors.len(), one.errors.len(), &all.errors[0]), (2, 1, &one.errors[0]));
    assert!(all.to_string().ends_with(" (and 1 more error)") && one.to_string() == one.errors[0].to_string());
    let e = r.into_result().unwrap_err();
    let ok = parse_program(&arena, "1 + 2");
    assert!(ok.ok());
    assert_eq!(to_sexp(&ok.value.unwrap()), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
    // Errors own their strings: they outlive the arena, as `?` with a boxed error needs
    drop(arena);
    let first = &e.errors[0];
    assert_eq!((&*first.found, first.expected.len() > 1), ("\"*\"", true));
    let e: Box<dyn std::error::Error + Send + Sync> = Box::new(e);
    assert_eq!(e.to_string(), "1:5: expected an expression after `+`, found \"*\"");
}

/// Tokens can be made by another lexer, with values of the arena.
#[test]
fn external_tokens() {
    let arena = Arena::new();
    let tok = |kind, value, text| Token { kind, value, loc: NO_LOC, text };
    let toks = vec![
        tok(TOK_IDENT, StackValue::new(&arena, "x"), "x"),
        tok(TOK_PLUS, StackValue::unit(), "+"),
        tok(TOK_NUM, StackValue::new(&arena, 7i64), "7"),
        tok(TOK_EOF, StackValue::unit(), ""),
    ];
    let p = parse_program_tokens(&arena, toks.clone()).into_result().unwrap();
    assert_eq!(p.main, parse_program(&arena, "x + 7").into_result().unwrap().main);
    // EOF at the end may be left out
    assert_eq!(parse_program_tokens(&arena, toks[..3].to_vec()).into_result().unwrap().main, p.main);
    assert_eq!(parse_program_tokens(&arena, vec![]).errors[0].found, "end of input");
    let toks = tokenize(&arena, "1 $");
    assert_eq!(toks.iter().map(|t| t.kind).collect::<Vec<_>>(), [TOK_NUM, 1, TOK_EOF]);
    assert_eq!(toks[1].value.get::<ErrorValue>().unwrap().to_error(), parse_program_tokens(&arena, toks).errors[0]);
}

fn drive<'a>(arena: &'a Arena, mut cp: Checkpoint<'a>, src: &str) -> Checkpoint<'a> {
    let mut toks = tokenize(arena, src).into_iter();
    loop {
        cp = match &cp {
            Checkpoint::InputNeeded(_) => cp.offer(toks.next().unwrap()),
            Checkpoint::Accepted { .. } | Checkpoint::Rejected { .. } => return cp,
            _ => cp.resume(),
        }
    }
}

#[test]
fn checkpoints_are_persistent() {
    let arena = Arena::new();
    let mut cp = start_program(&arena);
    for tok in tokenize(&arena, "1") {
        if tok.kind == TOK_EOF {
            break;
        }
        cp = cp.offer(tok);
        while matches!(cp, Checkpoint::Shifting { .. } | Checkpoint::AboutToReduce { .. }) {
            cp = cp.resume();
        }
    }
    let saved = cp;
    let Checkpoint::Accepted { value, .. } = drive(&arena, saved.clone(), "* 3") else { panic!() };
    let p: Program = value.get().unwrap();
    assert_eq!(to_sexp(&p), "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}");
    // A value of another type is not read as this one
    assert!(value.get::<Expr>().is_none() && value.get::<i64>().is_none());
    let Checkpoint::Accepted { value, .. } = drive(&arena, saved.clone(), "- 4") else { panic!() };
    assert_eq!(to_sexp(&value.get::<Program>().unwrap()), "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}");
    let Checkpoint::Rejected { error, .. } = drive(&arena, saved.clone(), ")") else { panic!() };
    assert_eq!(error.found, "\")\"");
    let Checkpoint::InputNeeded(env) = &saved else { panic!() };
    assert_eq!(env.expected_tokens()[0], "end of input");
    assert!(env.acceptable(TOK_PLUS) && !env.acceptable(TOK_NUM));
    let top = env.top().unwrap();
    // The action that makes an expr of the number has run: it needs no next token
    assert_eq!((top.symbol, to_sexp(&top.value.get::<Expr>().unwrap())), ("expr", "(Num 1)".to_string()));
    let items: Vec<String> = env.items(None).iter().map(|i| i.to_string()).collect();
    assert_eq!((items.len(), &items[0][..]), (5, "program -> list(def) expr ."));
    assert_eq!(env.pop().unwrap().top().unwrap().symbol, "list(def)");
    let Checkpoint::InputNeeded(e0) = start_program(&arena) else { panic!() };
    assert!(e0.top().is_none());
}

#[test]
#[should_panic(expected = "wrong type")]
fn checkpoint_checks_token_values() {
    let arena = Arena::new();
    let cp = start_program(&arena);
    // NUM carries an int, not a string
    let tok = Token { kind: TOK_NUM, value: StackValue::new(&arena, "1"), loc: NO_LOC, text: "1" };
    let _ = cp.offer(tok);
}

fn parse_owned(text: &str) -> Result<Owned<Program<'static>>, ParseError> {
    Owned::try_new(|a| parse_program(a, text).into_result())
}

const CALL: &str = "(Call :fn \"f\" :args [(Binop :op Add :lhs (Num 1) :rhs (Num 2)) (Var \"abc\")])";
const SRC: &str = "def f(x, y) = x * 2; def g() = 7; f(1 + 2, abc)";

/// `to_owned` copies a value of any type out of its arena, and `Owned::try_new` makes one without
/// a copy.
#[test]
fn owned() {
    let direct = parse_owned(&String::from(SRC)).unwrap();
    let (kept, def, defs, name, first, none) = {
        let arena = Arena::new();
        let p = parse_program(&arena, &String::from(SRC)).into_result().unwrap();
        (to_owned(p), to_owned(p.defs[1]), to_owned(p.defs), to_owned(p.defs[0].name), to_owned(p.defs.first().copied()), to_owned(None::<Def>))
    };
    assert_eq!(kept, direct);
    assert_eq!(to_sexp(&kept), to_sexp(&direct.get()));
    assert_eq!(format!("{:?}", kept), format!("{:?}", direct.get()));
    // Locations are copied too
    assert_eq!((def.get().name, def.get().loc.to_string()), ("g", "1:22-1:34".to_string()));
    assert_eq!((defs.get().len(), name.get(), first.get().unwrap().params.len(), none.get()), (2, "f", 2, None));
    assert_ne!(kept, parse_owned("1").unwrap());
    assert_eq!(parse_owned("1 + * 2").unwrap_err().errors[0].found, "\"*\"");
    // From an `Owned` as well
    let again = to_owned(kept.get().main);
    drop(kept);
    assert_eq!(to_sexp(&again), CALL);
    assert_eq!(Owned::<Expr>::new(|a| Expr::new(a, ExprKind::Num(5), NO_LOC)).get().kind, ExprKind::Num(5));
}

/// `map` keeps the arena alive for a part of the value.
#[test]
fn owned_parts() {
    fn consume(o: Owned<Program<'static>>) -> usize {
        o.get().defs.len()
    }
    let all = parse_owned(SRC).unwrap();
    let main = all.map::<Expr>(|p| p.main);
    let defs = all.map::<&[Def]>(|p| p.defs);
    let name = defs.map::<&str>(|d| d[1].name);
    let pair = all.map::<(&str, i64, Option<Expr>)>(|p| (p.defs[0].name, 3, Some(p.defs[0].body)));
    assert_eq!(all.clone(), all.map(|p| *p));
    assert_eq!(consume(all), 2);
    assert_eq!((defs.get().len(), name.get()), (2, "g"));
    drop(defs);
    assert_eq!(name.get(), "g");
    assert_eq!(to_sexp(&main), CALL);
    assert_eq!(to_sexp(&pair), "#(\"f\" 3 (Some (Binop :op Mul :lhs (Var \"x\") :rhs (Num 2))))");
}

/// All that a parse gives, without a lifetime.
#[test]
fn owned_result() {
    let r = Owned::<Program>::new_parsed(|a| parse_program(a, &String::from("def g() = 7; 1")));
    assert!(r.ok());
    assert_eq!(r.value.unwrap().get().defs[0].name, "g");
    let r = Owned::<Program>::new_parsed(|a| parse_program(a, "1 + * 2"));
    assert!(r.value.is_none() && r.errors.len() == 1);
}

/// An `Owned` can be shared between threads, sent to them and freed there.
#[test]
fn owned_threads() {
    fn assert_send_sync<T: Send + Sync + 'static>(_: &T) {}
    let all = parse_owned(SRC).unwrap();
    assert_send_sync(&all);
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| assert_eq!(all.get().defs[1].name, "g"));
        }
    });
    let main = all.map::<Expr>(|p| p.main);
    drop(all);
    let hs: Vec<_> = (0..3)
        .map(|_| {
            let c = main.clone();
            std::thread::spawn(move || to_sexp(&c))
        })
        .collect();
    let last = std::thread::spawn(move || to_sexp(&main));
    for h in hs.into_iter().chain([last]) {
        assert_eq!(h.join().unwrap(), CALL);
    }
}

/// A panic while an `Owned` is made frees its arena.
#[test]
fn owned_panic() {
    let r = std::panic::catch_unwind(|| {
        Owned::<Program>::new(|a| {
            parse_program(a, "1").value.unwrap();
            panic!("stop")
        })
    });
    assert!(r.is_err());
}

/// One arena can hold several parses; `reset` reuses its memory once no value is borrowed.
#[test]
fn arena_reset() {
    let mut arena = Arena::new();
    let a = parse_program(&arena, "1 + 2").value.unwrap();
    let b = parse_program(&arena, "3 * 4").value.unwrap();
    assert_eq!(to_sexp(&a.main), "(Binop :op Add :lhs (Num 1) :rhs (Num 2))");
    assert_eq!(to_sexp(&b.main), "(Binop :op Mul :lhs (Num 3) :rhs (Num 4))");
    let kept = to_owned(b);
    arena.reset();
    assert_eq!(arena.allocated_bytes(), 0);
    let c = parse_program(&arena, "5").value.unwrap();
    assert_eq!(to_sexp(&c), "{Program :defs [] :main (Num 5)}");
    assert_eq!(to_sexp(&kept.get().main), "(Binop :op Mul :lhs (Num 3) :rhs (Num 4))");
}

/// Maps in an arena are persistent: every version stays usable.
#[test]
fn arena_maps() {
    let arena = Arena::new();
    let m0: Map<'_, &str, i64> = Map::new();
    let mut versions = vec![m0];
    for i in 0..200 {
        let k = arena.alloc_str(&format!("k{}", i % 50));
        versions.push(versions.last().unwrap().set(&arena, k, i));
    }
    let m1 = versions[10];
    let m2 = m1.remove(&arena, &"k3").set(&arena, "new", -1);
    assert_eq!(m0.len(), 0);
    assert_eq!((m1.len(), m1.get(&"k3"), m1.get(&"k9"), m1.get(&"k10")), (10, Some(3), Some(9), None));
    assert_eq!((m2.len(), m2.get(&"k3"), m2.get(&"new")), (10, None, Some(-1)));
    let last = versions.last().unwrap();
    assert_eq!((last.len(), last.get(&"k0"), last.get(&"k49")), (50, Some(150), Some(199)));
    for (i, m) in versions.iter().enumerate() {
        assert_eq!(m.len(), i.min(50));
        let keys: Vec<&str> = m.entries().iter().map(|e| e.0).collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }
    assert_eq!(to_sexp(&m2.remove(&arena, &"k0").remove(&arena, &"k1")), "(Map (\"k2\" 2) (\"k4\" 4) (\"k5\" 5) (\"k6\" 6) (\"k7\" 7) (\"k8\" 8) (\"k9\" 9) (\"new\" -1))");
    let o = to_owned(m2);
    drop(arena);
    assert_eq!((o.get().get(&"new"), o.get().len()), (Some(-1), 10));
    assert_eq!(o.get().entries().len(), 10);
}

/// Sizes that overflow panic; they must not wrap around to a small one.
#[test]
fn arena_huge_sizes() {
    for n in [usize::MAX, usize::MAX - 7, usize::MAX - 15, isize::MAX as usize] {
        for used in [false, true] {
            let r = std::panic::catch_unwind(|| {
                let arena = Arena::new();
                if used {
                    arena.alloc(1u8);
                }
                arena.alloc_slice_with(n, |_| -> u8 { panic!("allocated {}", n) }).len()
            });
            let e = r.unwrap_err();
            let msg = e.downcast_ref::<String>().cloned().unwrap_or_else(|| e.downcast_ref::<&str>().unwrap().to_string());
            assert_eq!(msg, "polypact: arena chunk too large");
        }
    }
    assert!(std::panic::catch_unwind(|| Arena::new().alloc_slice_with(usize::MAX / 4, |i| i).len()).is_err());
}
