//! Rust API tests against the generated calc module (compiled with `rustc --test`).
mod calc;
use calc::*;

#[test]
fn typed_result() {
    let p = parse_program("def f(x) = x * 2; f(1 + 2)").unwrap();
    assert_eq!(p.defs.len(), 1);
    assert_eq!(p.defs[0].name, "f");
    assert_eq!(&*p.defs[0].params, &["x".to_string()]);
    assert_eq!(p.defs[0].loc.to_string(), "1:1-1:18");
    let ExprKind::Call { fn_, args } = &p.main.kind else { panic!("{:?}", p.main) };
    assert_eq!(fn_, "f");
    let ExprKind::Binop { op, .. } = &args[0].kind else { panic!() };
    assert_eq!(*op, Binop::Add);
    assert_eq!(args[0].loc.to_string(), "1:21-1:26");
    // Equality ignores locations
    assert_eq!(parse_program("1+2").unwrap().main, parse_program(" 1 + 2").unwrap().main);
}

#[test]
fn errors() {
    let e = parse_program("1 + * 2").unwrap_err();
    assert_eq!(e.found, "\"*\"");
    assert_eq!(e.to_string(), "1:5: expected an expression after `+`, found \"*\"");
    let r = try_parse_program("1 + * 2");
    assert!(!r.accepted && !r.ok() && r.value.is_none() && r.errors.len() == 1);
    let ok = try_parse_program("1 + 2");
    assert!(ok.ok());
    assert_eq!(to_sexp(ok.value.as_ref().unwrap()), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
}

fn drive<'a>(arena: &'a Arena, mut cp: Checkpoint<'a>, src: &'a str) -> Checkpoint<'a> {
    let mut toks = tokenize_in(arena, src).into_iter();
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
    for tok in tokenize_in(&arena, "1") {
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
    let p: arena::Program = value.get().unwrap();
    assert_eq!(to_sexp(&p), "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}");
    // A value of another type is not read as this one
    assert!(value.get::<arena::Expr>().is_none() && value.get::<i64>().is_none());
    let Checkpoint::Accepted { value, .. } = drive(&arena, saved.clone(), "- 4") else { panic!() };
    assert_eq!(to_sexp(&value.get::<arena::Program>().unwrap()), "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}");
    let Checkpoint::Rejected { error, .. } = drive(&arena, saved.clone(), ")") else { panic!() };
    assert_eq!(error.found, "\")\"");
    let Checkpoint::InputNeeded(env) = &saved else { panic!() };
    assert_eq!(env.expected_tokens()[0], "end of input");
    assert!(env.acceptable(TOK_PLUS) && !env.acceptable(TOK_NUM));
    let top = env.top().unwrap();
    assert_eq!((top.symbol, top.value.get::<i64>()), ("NUM", Some(1)));
    let items: Vec<String> = env.items(None).iter().map(|i| i.to_string()).collect();
    assert_eq!(items, ["expr -> NUM ."]);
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
    let tok = arena::Token { kind: TOK_NUM, value: arena::Value::new(&arena, "1"), loc: NO_LOC, text: "1" };
    let _ = cp.offer(tok);
}

/// The arena tier: values borrow from the arena and the input; `to_owned()` copies them out.
#[test]
fn arena_tier() {
    let src = String::from("def f(x, y) = x * 2; f(1 + 2, abc)");
    let owned = parse_program(&src).unwrap();
    let copy = {
        let arena = Arena::new();
        let p: arena::Program<'_> = parse_program_in(&arena, &src).unwrap();
        assert_eq!(p.defs.len(), 1);
        assert_eq!(p.defs[0].name, "f");
        assert_eq!(p.defs[0].params, &["x", "y"]);
        assert_eq!(p.defs[0].loc.to_string(), "1:1-1:21");
        // Identifiers borrow their text from the input
        assert!(src.as_bytes().as_ptr_range().contains(&p.defs[0].name.as_ptr()));
        let arena::ExprKind::Call { fn_, args } = p.main.kind else { panic!("{:?}", p.main) };
        assert_eq!(fn_, "f");
        let arena::ExprKind::Binop { op, lhs, .. } = args[0].kind else { panic!() };
        assert_eq!(op, Binop::Add);
        assert!(matches!(lhs.kind, arena::ExprKind::Num(1)));
        assert_eq!(args[0].loc.to_string(), "1:24-1:29");
        assert_eq!(to_sexp(&p), to_sexp(&owned));
        // Handles are `Copy`; equality ignores locations
        let q = parse_program_in(&arena, "def f(x,y)=x*2;f(1+2,abc)").unwrap();
        assert_eq!(p.main, q.main);
        assert!(arena.allocated_bytes() > 0);
        p.to_owned()
    };
    // The copy outlives the arena and equals the owned parse
    assert_eq!(copy, owned);
    assert_eq!(to_sexp(&copy), to_sexp(&owned));
    // And back into an arena
    let arena = Arena::new();
    let back: arena::Program = copy.to_arena(&arena);
    assert_eq!(to_sexp(&back), to_sexp(&owned));
    let r = try_parse_program_in(&arena, "1 + * 2");
    assert!(!r.accepted && r.value.is_none() && r.errors.len() == 1);
    let e = parse_program_in(&arena, "1 + * 2").unwrap_err();
    assert_eq!(e.to_string(), "1:5: expected an expression after `+`, found \"*\"");
}

/// One arena can hold several parses; `reset` reuses its memory once no value is borrowed.
#[test]
fn arena_reset() {
    let mut arena = Arena::new();
    let a = parse_program_in(&arena, "1 + 2").unwrap();
    let b = parse_program_in(&arena, "3 * 4").unwrap();
    assert_eq!(to_sexp(&a.main), "(Binop :op Add :lhs (Num 1) :rhs (Num 2))");
    assert_eq!(to_sexp(&b.main), "(Binop :op Mul :lhs (Num 3) :rhs (Num 4))");
    let kept = b.to_owned();
    arena.reset();
    assert_eq!(arena.allocated_bytes(), 0);
    let c = parse_program_in(&arena, "5").unwrap();
    assert_eq!(to_sexp(&c), "{Program :defs [] :main (Num 5)}");
    assert_eq!(to_sexp(&kept.main), "(Binop :op Mul :lhs (Num 3) :rhs (Num 4))");
}

/// Maps in an arena are persistent: every version stays usable.
#[test]
fn arena_maps() {
    let arena = Arena::new();
    let m0: arena::Map<'_, &str, i64> = arena::Map::new();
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
    // Owned and back
    let o = m2.to_owned_value();
    assert_eq!(o.get(&"new".to_string()), Some(-1));
    assert_eq!(o.to_arena(&arena), m2);
}
