//! How deep the values of a parse are nested (docs/DESIGN.md §6.7): the parsers keep the depth of each
//! value beside it, and stop where one is nested deeper than they are told, since code that follows
//! a value may take stack for each level. Only values that hold values of their own type can be nested as deep as
//! the input is long, so the parsers count only those, and only at the productions that `nesting` names.

use super::code::*;
use super::facts::reachable;
use crate::grammar::{GSym, Grammar};

/// What a production does with the depths of the values of its right-hand side
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct Nesting {
    /// It makes a value that holds those of `of`: one level more
    pub adds: bool,
    /// The right-hand-side symbols whose values it uses and which may be nested. The depth is that of the
    /// deepest, 0 if there are none
    pub of: Vec<usize>,
}

/// By production. None: the depth of its value need not be known, since the grammar limits it or the type
/// does.
pub fn nesting(g: &Grammar, code: &mut Code) -> Vec<Option<Nesting>> {
    let nonterms: Vec<TyId> = g.nonterms.iter().map(|n| code.types.of(&n.ty)).collect();
    let code = &*code;
    // The declared types that hold themselves, and those with one of them inside
    let own: Vec<bool> = (0..code.types.all.len())
        .map(|k| {
            let t = TyId(k as u32);
            matches!(code.types.get(t), Type::Named(_)) && reachable(&code.types, super::facts::parts(&code.types, t))[k]
        })
        .collect();
    let holds: Vec<bool> = (0..own.len()).map(|k| reachable(&code.types, vec![TyId(k as u32)]).iter().zip(&own).any(|(r, o)| *r && *o)).collect();
    let makes = makes(code, &own, &holds);

    let deep = |nt: usize| holds[nonterms[nt].index()];
    let mut out: Vec<Option<Nesting>> = Vec::new();
    for (p, action) in g.prods.iter().zip(&code.actions) {
        let used: Vec<usize> = match action {
            ProdAction::Accept | ProdAction::BuilderNil => vec![],
            ProdAction::Pick(i) => vec![*i],
            ProdAction::BuilderOne | ProdAction::Freeze => vec![0],
            ProdAction::BuilderPush { list, elem } => vec![*list, *elem],
            ProdAction::Run(f) => {
                let rhs = code.fun(*f).params.iter().filter_map(|q| match q.source {
                    ParamSource::Rhs(j) => Some(j),
                    _ => None,
                });
                rhs.collect()
            }
        };
        let of: Vec<usize> = used.into_iter().filter(|&j| matches!(p.rhs[j], GSym::N(n) if deep(n))).collect();
        let adds = !of.is_empty() && matches!(action, ProdAction::Run(f) if makes[f.index()]);
        out.push((*action != ProdAction::Accept && deep(p.lhs)).then_some(Nesting { adds, of }));
    }

    // The nonterminals in whose values the values of others are. Those in a cycle with a production that adds a
    // level can be nested without a limit, and only what may have one of them inside counts
    let n = g.nonterms.len();
    let (mut into, mut from) = (vec![vec![]; n], vec![vec![]; n]);
    for (p, d) in g.prods.iter().zip(&out) {
        for &j in d.iter().flat_map(|d| &d.of) {
            if let GSym::N(k) = p.rhs[j] {
                into[p.lhs].push(k);
                from[k].push(p.lhs);
            }
        }
    }
    let cycle = cycles(&into, &from);
    let mut counts = vec![false; n];
    let mut todo = Vec::new();
    for (p, d) in g.prods.iter().zip(&out) {
        if d.as_ref().is_some_and(|d| d.adds && d.of.iter().any(|&j| matches!(p.rhs[j], GSym::N(k) if cycle[k] == cycle[p.lhs]))) {
            todo.push(p.lhs);
        }
    }
    while let Some(x) = todo.pop() {
        if !std::mem::replace(&mut counts[x], true) {
            todo.extend(&from[x]);
        }
    }
    for (p, d) in g.prods.iter().zip(&mut out) {
        if !counts[p.lhs] {
            *d = None;
        } else if let Some(d) = d {
            d.of.retain(|&j| matches!(p.rhs[j], GSym::N(k) if counts[k]));
            d.adds &= !d.of.is_empty();
        }
    }
    out
}

/// A number for each node of a graph, given with its edges in both directions: the same for those that
/// reach each other
fn cycles(into: &[Vec<usize>], from: &[Vec<usize>]) -> Vec<usize> {
    // The nodes in the order in which a depth-first walk leaves them
    let (mut seen, mut left) = (vec![false; into.len()], Vec::new());
    for root in 0..into.len() {
        let mut path = vec![(root, 0)];
        while let Some((x, next)) = path.last_mut() {
            if *next == 0 && std::mem::replace(&mut seen[*x], true) {
                path.pop();
            } else if let Some(&y) = into[*x].get(*next) {
                *next += 1;
                path.push((y, 0));
            } else {
                left.push(*x);
                path.pop();
            }
        }
    }
    let mut out = vec![usize::MAX; into.len()];
    for &root in left.iter().rev() {
        let mut todo = vec![root];
        while let Some(x) = todo.pop() {
            if out[x] == usize::MAX {
                out[x] = root;
                todo.extend(&from[x]);
            }
        }
    }
    out
}

/// The functions that make a value of a type that holds itself, themselves or in what they call. An
/// extern that returns one may have made it
fn makes(code: &Code, own: &[bool], holds: &[bool]) -> Vec<bool> {
    struct Own<'a> {
        code: &'a Code,
        own: &'a [bool],
        holds: &'a [bool],
        makes: bool,
        calls: Vec<usize>,
    }
    impl Visit for Own<'_> {
        fn stmt(&mut self, s: &Stmt) {
            match s.op() {
                Some(Op::Ctor { ty, .. } | Op::Record { ty, .. }) => {
                    self.makes |= self.code.types.all.iter().zip(self.own).any(|(t, own)| *t == Type::Named(*ty) && *own);
                }
                Some(Op::Extern { ext, .. }) => self.makes |= self.holds[self.code.externs[*ext].ret.index()],
                Some(Op::Call { fun, .. }) => self.calls.push(fun.index()),
                _ => {}
            }
        }
    }
    let each = code.funs.iter().map(|f| {
        let mut o = Own { code, own, holds, makes: false, calls: vec![] };
        f.body.visit(&mut o);
        (o.makes, o.calls)
    });
    let (mut out, calls): (Vec<bool>, Vec<Vec<usize>>) = each.unzip();
    loop {
        let more: Vec<usize> = (0..out.len()).filter(|&f| !out[f] && calls[f].iter().any(|&g| out[g])).collect();
        if more.is_empty() {
            return out;
        }
        more.into_iter().for_each(|f| out[f] = true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_productions() {
        let src = r#"
grammar T
type E = Num(int) | Add(E, E) | Call(string, List<E>) | Neg(E) | Block(List<S>)
type S = Do(E) | Def(D)
type D = { name: string, args: List<string> }
type P = { all: List<S> }
fn twice(e: E) -> E = Neg(Neg(e))
token NUM(int) = /[0-9]+/ -> parse_int($text)
token ID(string) = /[a-z]+/
token "+" "-" "~" "(" ")" "{" "}" ";" "," "=" "[" "]"
skip / /
start main
rule main = | s=stmt* -> P { all: s }
rule stmt = | e=e ";" -> Do(e) | d=def ";" -> Def(d)
rule def = | x=ID "=" ps=names -> D { name: x, args: ps }
rule names = | -> [] | n=ID r=names -> [n, ..r]
rule e = | a=e "+" b=t -> Add(a, b) | t=t -> t
rule t =
  | n=NUM                -> Num(n)
  | "(" e=e ")"          -> e
  | f=ID "(" a=args ")"  -> Call(f, a)
  | "-" t=t              -> twice(t)
  | "~" _t=t             -> Num(0)
  | "{" s=stmt* "}"      -> Block(s)
rule args = | e=e -> [e] | e=e "," r=args -> [e, ..r]
"#;
        let (c, g) = crate::lower::tests::load(src).unwrap();
        let mut code = crate::lower::lower(&c, &g, false);
        let got: Vec<String> = (nesting(&g, &mut code).iter().enumerate())
            .filter_map(|(p, d)| d.as_ref().map(|d| format!("{}: {:?}{}", g.show_prod(p, None), d.of, if d.adds { " + 1" } else { "" })))
            .collect();
        let want = [
            "main -> list(stmt): [0]",
            "stmt -> e \";\": [0] + 1",
            // A definition holds no statement
            "stmt -> def \";\": []",
            "e -> e \"+\" t: [0, 2] + 1",
            "e -> t: [0]",
            "t -> NUM: []",
            "t -> \"(\" e \")\": [1]",
            "t -> ID \"(\" args \")\": [2] + 1",
            "t -> \"-\" t: [1] + 1",
            "t -> \"~\" t: []",
            "t -> \"{\" list(stmt) \"}\": [1] + 1",
            "args -> e: [0]",
            "args -> e \",\" args: [0, 2]",
        ];
        let got: Vec<&String> = got.iter().filter(|x| !x.starts_with("list")).collect();
        assert_eq!(got, want);

        // Without the block nothing in it holds a statement, and a sum of numbers is no nested value
        let flat = "grammar T\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\ntoken \"+\"\nskip / /\nstart e\nrule e = | a=e \"+\" b=NUM -> a + b | n=NUM -> n\n";
        let (c, g) = crate::lower::tests::load(flat).unwrap();
        let mut code = crate::lower::lower(&c, &g, false);
        assert!(nesting(&g, &mut code).iter().all(|d| d.is_none()));
    }
}
