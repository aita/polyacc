//! The names are those that the backends generate now, with their own namers. This goes with those.

use super::names::Names;
use crate::backend::OutputFile;
use crate::elab::types::{Ty, TypeId};
use crate::elab::Checked;
use crate::grammar::{Grammar, Variants};
use std::collections::{HashMap, HashSet};

/// Names that are taken in some target, or that several things have there
const CLASHES: &str = r#"
grammar Token

type Kind = P | Pos | Self | EOF | Enum | N1
type ExprKind = Q | List(int)
type Expr = Num(int, string) | Tag { tag: int, loc: loc, switch: string } | Some_ { loc: int, l: int, class: bool }
          | Error | Kind_ | Loc | With_X { with_loc: int, end: int, val: int, a: int, ty_x: int, f0: int, location: loc }
type Node = { tag: int, loc: loc, self: int, get: int, new: bool, wait: int, hash_code: int }
type Features = { x: Expr }
type Levels = Tokenize | Start | ParsePos
type Two_words = { a_b: int, aB: int }
type TwoWords = Class | Def { int: int }
type Mode = Slow | Fast { x: Node }
type Tuple2 = A1 | A2(int)
type TyFrame = B1 | B2(int)
diagnostic(CL01) Get(int)
diagnostic Class_
diagnostic Set
diagnostic None_ { at: int }

feature with_mode
feature mode = | slow | fast | int
feature class = | default | new

extern ctx(int) -> int
extern switch(string) -> string
extern get_class(int) -> int
extern print_all(int) -> ()

token NUM(int) = /[0-9]+/
token INT = /i/
token "int" "int_" "INT" "+" "class" "end"
skip /[ \n]+/

start pos
start expr
start to_sexp
start tokenize
start function
start expr_tokens

fn pos_tokens(x: int) -> int = ctx(x)

fn check(x: Expr) -> () = match x with Num(_, _) -> error(Get(1), "x") | _ -> ()

#[check(check)]
rule pos = | "+" x=expr { x }
rule expr = | n=NUM { Num(pos_tokens(n), switch("")) }
rule to_sexp = | INT n=NUM { get_class(n) }
rule tokenize = | "int" "int_" { 1 }
rule function = | "INT" "class" "end" { print_all(1); 2 }
rule expr_tokens = | "+" { 3 }
"#;

/// For the specs of the repository, and one with names that are taken
#[test]
fn names_as_now() {
    type Check = fn(&Checked, &Grammar, Option<&Variants>);
    let checks: [(&str, Check); 8] = [
        ("C", crate::backend::c::style::check),
        ("C++", crate::backend::cpp::style::check),
        ("Go", crate::backend::go::style::check),
        ("Java", crate::backend::java::style::check),
        ("OCaml", crate::backend::ocaml::style::check),
        ("Python", crate::backend::python::style::check),
        ("Rust", crate::backend::rust::style::check),
        ("TypeScript", crate::backend::ts::style::check),
    ];
    let clashes = ("CLASHES".to_string(), crate::lower::tests::load(CLASHES));
    let files = crate::lower::tests::specs().into_iter().map(|p| (p.display().to_string(), crate::lower::tests::load_file(&p)));
    let mut n = 0;
    for (name, spec) in std::iter::once(clashes).chain(files) {
        let (c, g) = match spec {
            Ok(x) => x,
            Err(e) if n == 0 => panic!("{}", e),
            Err(_) => continue,
        };
        // The tables of the large grammars take too long for this test, and no backend but the
        // interpreter has effects
        let small = g.prods.len() <= 120 && crate::backend::effects_unsupported(&c, "").is_empty();
        let v = small.then(|| crate::grammar::variants(&c, &g).ok()).flatten();
        assert!(n > 0 || v.is_some(), "the first spec has conflicts");
        for (lang, check) in checks {
            if let Err(e) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&c, &g, v.as_ref()))) {
                eprintln!("in the {} of {}", lang, name);
                std::panic::resume_unwind(e);
            }
        }
        n += 1;
    }
    assert!(n > 40, "only {} specs", n);
}

/// The types of symbols and of the parts of definitions
pub fn each_type(c: &Checked, g: &Grammar) -> Vec<Ty> {
    let defs = (0..c.types.decls.len()).filter(|k| *k != c.syntax_error_type.0 as usize).flat_map(|k| Ty::Named(TypeId(k as u32)).parts(&c.types));
    defs.chain(g.nonterms.iter().map(|n| n.ty.clone())).collect()
}

/// The names that a backend has now
pub struct Now<'a> {
    pub terminals: Vec<String>,
    pub types: Vec<String>,
    /// Those it has: some have none for the constructors of an enum
    pub ctors: HashMap<(TypeId, usize), String>,
    pub ctor_fields: &'a dyn Fn(TypeId, usize) -> Vec<String>,
    pub record_fields: &'a dyn Fn(TypeId) -> Vec<String>,
    pub features: String,
    /// Empty for a boolean
    pub feature_types: Vec<String>,
    pub levels: String,
    /// What it generates, for the names that it makes up on the way
    pub generated: &'a dyn Fn(&Variants) -> Vec<OutputFile>,
}

impl Now<'_> {
    /// `v`: to look also at what is generated
    pub fn compare(self, c: &Checked, v: Option<&Variants>, n: &Names) {
        assert_eq!(n.terminals, self.terminals);
        assert_eq!(n.types.iter().map(|t| t.name.clone()).collect::<Vec<_>>(), self.types);
        for (i, t) in n.types.iter().enumerate() {
            let id = TypeId(i as u32);
            for (k, x) in t.ctors.iter().enumerate() {
                assert_eq!(Some(&x.name), self.ctors.get(&(id, k)).or(c.types.get(id).is_enum().then_some(&x.name)));
                assert_eq!(x.fields, (self.ctor_fields)(id, k), "{}", x.name);
            }
            if c.types.record_fields(id).is_some() {
                assert_eq!(t.record.fields, (self.record_fields)(id));
            }
        }
        assert_eq!(self.ctors.keys().filter(|(t, k)| n.types[t.0 as usize].ctors.get(*k).is_none()).count(), 0);
        assert_eq!(n.features, self.features);
        assert_eq!(n.feature.iter().map(|f| f.ty.clone()).collect::<Vec<_>>(), self.feature_types);
        assert_eq!(n.levels, self.levels);

        let Some(v) = v else { return };
        let files = (self.generated)(v);
        let words: HashSet<&str> = files.iter().flat_map(|f| f.contents.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '\''))).collect();
        let features = n.feature.iter().flat_map(|f| f.values.iter().chain([&f.field]));
        // A GLR parser does not go step by step
        let starts = n.starts.iter().flat_map(|s| &s.parts).filter(|(p, _)| !(c.glr && p.eq_ignore_ascii_case("start"))).map(|(_, name)| name);
        for name in features.chain(&n.externs).chain(&n.level_fields).chain(starts) {
            assert!(words.contains(name.trim_start_matches('`')), "nothing is called {}", name);
        }
    }
}
