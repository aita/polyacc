//! Input of another dialect (DESIGN.md §7.7) in the interpreter: the limits, which the drivers of tests/cross do not
//! set, and how many places are reported.

use polypact::interp::{Interp, Level};

fn interp(spec: &str) -> Interp {
    let out = polypact::check("t.polypact", spec);
    let (Some(c), Some((g, v))) = (out.checked, out.grammar) else { panic!("{:?}", out.diags.items) };
    Interp::new(c, g, v)
}

/// The columns and messages of the errors in the default configuration
fn errors(it: &Interp, text: &str) -> Vec<String> {
    it.parse(0, "s", text, 0).unwrap().errors.iter().map(|e| format!("{} {}", e.loc.start.col, e.message)).collect()
}

const DEEP: &str = r#"
feature ext
type T = Leaf | Node(T)
token "x" "+"
#[when(ext)]
token "!"
start s
rule s = | t=t -> t | #[when(ext)] t=t "!" -> t
rule t = | "x" -> Leaf | t=t "+" -> Node(t)
"#;

/// The depth that the caller allows also holds while other dialects are tried
#[test]
fn max_depth() {
    let effects = format!("grammar T\neffect E = | note() -> int\nhandler H(n: int = 0) : E = | note() -> n := n + 1; n\n{}", DEEP.replace("-> Leaf", "-> if note() > 0 then Leaf else Leaf"));
    let glr = format!("#[glr]\n#[expect(0)]\ngrammar T\n{}", DEEP);
    for (spec, unknown) in [(effects, "unexpected character '!'"), (glr, "\"!\" requires ext")] {
        let it = interp(&spec);
        let text = format!("x{}!", "+".repeat(1500));
        // (With effects the actions decide whether the dialect takes the text)
        assert!(errors(&it, &text).contains(&format!("1502 {}", unknown)), "{:?}", errors(&it, &text));
        it.set_max_depth(2000);
        assert_eq!(errors(&it, &text).last().unwrap(), "1502 \"!\" requires ext");
    }
}

/// So does the limit of a GLR parser
#[test]
fn glr_limit() {
    let it = interp(
        r#"
#[glr]
#[expect(0)]
grammar T
feature ext
token "x"
#[when(ext)]
token "!"
start s
rule s = | "x" -> () | #[when(ext)] "!" t -> ()
rule t = | a -> () | t a -> ()
rule a = | b -> ()
rule b = | c -> ()
rule c = | "x" -> ()
"#,
    );
    let text = format!("!{}", "x".repeat(1000));
    assert_eq!(errors(&it, &text)[0], "1 \"!\" requires ext");
    it.set_glr_limit(1);
    assert_eq!(errors(&it, &text)[0], "1 unexpected character '!'");
}

/// At most 100 places, those of tokens and skips together, in the order of the text
#[test]
fn places() {
    let it = interp(
        r#"
grammar T
feature ext
token "x"
#[when(ext)]
token "!"
#[when(ext)]
skip HASH = /#/
start s
rule s = | xs=item* -> ()
rule item = | "x" -> () | #[when(ext)] "!" -> ()
"#,
    );
    let all = errors(&it, &"x#!".repeat(120));
    assert_eq!(all.len(), 100);
    assert_eq!(all[..3], ["2 HASH requires ext", "3 \"!\" requires ext", "5 HASH requires ext"]);
    it.set_lenient(Some(Level::Warning));
    let r = it.parse(0, "s", &"x#!".repeat(120), 0).unwrap();
    assert!(r.value.is_some() && r.errors.is_empty());
    assert_eq!(r.diagnostics.len(), 100);
}

/// Several declarations with the same condition say it once
#[test]
fn conditions() {
    let it = interp(
        r#"
grammar T
feature std = | v1 | v2
token "x"
#[when(std >= v2)]
#[enter(a)]
token "a"
#[when(std >= v2)]
#[enter(b)]
token "b"
#[when(std >= v2)]
inside a =
  #[leave]
  token END = /e/
#[when(std >= v2)]
inside b =
  #[leave]
  token END = /e+/
start s
rule s = | "x" -> () | #[when(std >= v2)] "a" END -> () | #[when(std >= v2)] "b" END -> ()
"#,
    );
    assert_eq!(errors(&it, "ae"), ["1 \"a\" requires std >= v2", "2 END requires std >= v2"]);
}
