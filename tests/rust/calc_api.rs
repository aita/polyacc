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
    assert_eq!(e.to_string(), "1:5: unexpected \"*\"; expected NUM, IDENT, \"-\", \"(\", \"let\", \"if\"");
    let r = try_parse_program("1 + * 2");
    assert!(!r.accepted && !r.ok() && r.value.is_none() && r.errors.len() == 1);
    let ok = try_parse_program("1 + 2");
    assert!(ok.ok());
    assert_eq!(to_sexp(ok.value.as_ref().unwrap()), "{Program :defs [] :main (Binop :op Add :lhs (Num 1) :rhs (Num 2))}");
}

fn drive(mut cp: Checkpoint<'static>, src: &str) -> Checkpoint<'static> {
    let mut toks = tokenize(src).into_iter();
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
    let mut cp = start_program();
    for tok in tokenize("1") {
        if tok.kind == TOK_EOF {
            break;
        }
        cp = cp.offer(tok);
        while matches!(cp, Checkpoint::Shifting { .. } | Checkpoint::AboutToReduce { .. }) {
            cp = cp.resume();
        }
    }
    let saved = cp;
    let Checkpoint::Accepted { value, .. } = drive(saved.clone(), "* 3") else { panic!() };
    let p: Program = value_as(&value).unwrap();
    assert_eq!(to_sexp(&p), "{Program :defs [] :main (Binop :op Mul :lhs (Num 1) :rhs (Num 3))}");
    let Checkpoint::Accepted { value, .. } = drive(saved.clone(), "- 4") else { panic!() };
    assert_eq!(to_sexp(&value_as::<Program>(&value).unwrap()), "{Program :defs [] :main (Binop :op Sub :lhs (Num 1) :rhs (Num 4))}");
    let Checkpoint::Rejected { error, .. } = drive(saved.clone(), ")") else { panic!() };
    assert_eq!(error.found, "\")\"");
    let Checkpoint::InputNeeded(env) = &saved else { panic!() };
    assert_eq!(env.expected_tokens()[0], "end of input");
    assert!(env.acceptable(TOK_PLUS) && !env.acceptable(TOK_NUM));
    let top = env.top().unwrap();
    assert_eq!((top.symbol, value_as::<i64>(&top.value)), ("NUM", Some(1)));
    let items: Vec<String> = env.items(None).iter().map(|i| i.to_string()).collect();
    assert_eq!(items, ["expr -> NUM ."]);
    assert_eq!(env.pop().unwrap().top().unwrap().symbol, "list(def)");
    let Checkpoint::InputNeeded(e0) = start_program() else { panic!() };
    assert!(e0.top().is_none());
}
