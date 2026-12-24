//! What backends ask about types, computed once for all: which are used, which the host sees, where
//! there are strings and nodes in them. They are facts and not layouts: how an `Option<Expr>` is
//! represented is for each backend to say.

use super::code::*;
use crate::elab::types::Ty;
use crate::elab::Checked;
use crate::grammar::Grammar;

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct TypeFacts {
    /// Some code or declaration has a value of it. (`SyntaxError` need not have one.)
    pub used: bool,
    /// The host can get or make a value of it: it is part of the value of a rule or token, of a
    /// diagnostic, of the state of a handler, or of a type of an extern
    pub public: bool,
    /// It holds a string, list, map or node, which lie in the arena where there is one
    pub arena: bool,
    /// Its values have no parts
    pub scalar: bool,
    /// There is an option of an option in it (in the types it is made of, not in definitions). The
    /// lookup in a map gives an option of its value, so that counts too
    pub nested_option: bool,
    /// An extern can have made a list, tuple, map, record or variant in it
    pub from_extern: bool,
    /// For a record: it holds itself through options, tuples and records only
    pub by_value_cycle: bool,
    /// For a definition: how to come to the nodes in each field of each constructor (of a record: one)
    pub nodes: Vec<Vec<Walk>>,
}

/// How to come to the nodes in a value. A node is a value of a declared type that is not an enum
#[derive(Clone, Debug, PartialEq)]
pub enum Walk {
    /// There are none
    Leaf,
    /// It is one, of this definition
    Node(usize),
    /// In the elements of a list
    Each(Box<Walk>),
    /// In what is in an option
    Maybe(Box<Walk>),
    /// In the parts of a tuple
    Parts(Vec<Walk>),
    /// In the values of a map
    Values(Box<Walk>),
}

/// The facts of all types of the code, by `TyId`. The types of the symbols are added to it.
pub fn facts(c: &Checked, g: &Grammar, code: &mut Code) -> Vec<TypeFacts> {
    let mut symbols: Vec<&Ty> = g.nonterms.iter().map(|n| &n.ty).chain(c.tokens.iter().map(|t| &t.ty)).collect();
    for r in &c.rules {
        symbols.push(&r.ty);
        symbols.extend(r.alts.iter().flat_map(|a| a.items.iter().map(|i| &i.ty)));
    }
    let mut public: Vec<TyId> = symbols.into_iter().map(|t| code.types.of(t)).collect();
    public.extend(code.externs.iter().flat_map(|x| x.params.iter().chain([&x.ret])));
    public.extend(code.handlers.iter().map(|h| h.state));
    let defs: Vec<TyId> = (0..code.types.defs.len()).map(|d| code.types.intern(Type::Named(d))).collect();
    let types = &code.types;
    let error = c.syntax_error_type.0 as usize;
    public.extend(c.diagnostic_type.map(|d| defs[d.0 as usize]));

    let mut used: Vec<TyId> = (0..defs.len()).filter(|d| *d != error).map(|d| defs[d]).collect();
    used.extend(&public);
    used.extend(code.funs.iter().flat_map(|f| f.vars.iter().map(|v| v.ty).chain([f.ret])));
    let mut literals = Literals(vec![]);
    code.funs.iter().for_each(|f| f.body.visit(&mut literals));
    used.append(&mut literals.0);
    let used = reachable(types, used);
    if used[defs[error].index()] {
        public.push(defs[error]);
    }
    let public = reachable(types, public);
    let made = reachable(types, code.externs.iter().map(|x| x.ret).collect());

    (0..types.all.len())
        .map(|k| {
            let t = TyId(k as u32);
            let inside = reachable(types, vec![t]);
            let def = match types.get(t) {
                Type::Named(d) => Some(*d),
                _ => None,
            };
            TypeFacts {
                used: used[k],
                public: public[k],
                arena: arena(types, t),
                scalar: is_scalar(types, t),
                nested_option: nested_option(types, t),
                from_extern: (0..types.all.len()).any(|x| inside[x] && made[x] && is_container(types, TyId(x as u32))),
                by_value_cycle: def.is_some_and(|d| by_value(types, d)[d]),
                nodes: match def {
                    Some(d) => match &types.defs[d].kind {
                        TypeDefKind::Variant(cs) => cs.iter().map(|x| x.fields.iter().map(|f| walk(types, error, f.ty)).collect()).collect(),
                        TypeDefKind::Record(fs) => vec![fs.iter().map(|f| walk(types, error, f.ty)).collect()],
                    },
                    None => vec![],
                },
            }
        })
        .collect()
}

/// The types of `None`, `[]` and empty maps: there need not be a variable of the type
struct Literals(Vec<TyId>);

impl Visit for Literals {
    fn atom(&mut self, a: &Atom) {
        if let Atom::Lit(Lit::None(t) | Lit::Nil(t) | Lit::MapEmpty(t)) = a {
            self.0.push(*t);
        }
    }
}

/// What a value is made of
pub(super) fn parts(types: &Types, t: TyId) -> Vec<TyId> {
    match types.get(t) {
        Type::List(x) | Type::Option(x) => vec![*x],
        Type::Map(k, v) => vec![*k, *v],
        Type::Tuple(xs) => xs.clone(),
        Type::Named(d) => match &types.defs[*d].kind {
            TypeDefKind::Variant(cs) => cs.iter().flat_map(|c| c.fields.iter().map(|f| f.ty)).collect(),
            TypeDefKind::Record(fs) => fs.iter().map(|f| f.ty).collect(),
        },
        _ => vec![],
    }
}

/// These and all types in them, by `TyId`
pub(super) fn reachable(types: &Types, mut todo: Vec<TyId>) -> Vec<bool> {
    let mut seen = vec![false; types.all.len()];
    while let Some(t) = todo.pop() {
        if !std::mem::replace(&mut seen[t.index()], true) {
            todo.extend(parts(types, t));
        }
    }
    seen
}

fn is_scalar(types: &Types, t: TyId) -> bool {
    match types.get(t) {
        Type::Int | Type::Float | Type::Bool | Type::Str | Type::Unit | Type::Loc => true,
        Type::Named(_) => types.is_enum(t),
        _ => false,
    }
}

fn is_container(types: &Types, t: TyId) -> bool {
    !is_scalar(types, t) && !matches!(types.get(t), Type::Option(_))
}

fn arena(types: &Types, t: TyId) -> bool {
    match types.get(t) {
        Type::Int | Type::Float | Type::Bool | Type::Loc | Type::Unit => false,
        Type::Str | Type::List(_) | Type::Map(..) => true,
        Type::Named(_) => !types.is_enum(t),
        Type::Option(x) => arena(types, *x),
        Type::Tuple(xs) => xs.iter().any(|x| arena(types, *x)),
    }
}

fn nested_option(types: &Types, t: TyId) -> bool {
    let option = |x: &TyId| matches!(types.get(*x), Type::Option(_));
    match types.get(t) {
        Type::Named(_) => false,
        Type::Option(x) | Type::Map(_, x) if option(x) => true,
        _ => parts(types, t).into_iter().any(|x| nested_option(types, x)),
    }
}

/// The records that a record holds by value, by definition
fn by_value(types: &Types, def: usize) -> Vec<bool> {
    let mut seen = vec![false; types.defs.len()];
    let mut todo: Vec<TyId> = types.fields(def).iter().map(|f| f.ty).collect();
    while let Some(t) = todo.pop() {
        let into = match types.get(t) {
            Type::Option(_) | Type::Tuple(_) => true,
            Type::Named(d) => matches!(types.defs[*d].kind, TypeDefKind::Record(_)) && !std::mem::replace(&mut seen[*d], true),
            _ => false,
        };
        if into {
            todo.extend(parts(types, t));
        }
    }
    seen
}

fn walk(types: &Types, error: usize, t: TyId) -> Walk {
    let inside = |x: &TyId, w: fn(Box<Walk>) -> Walk| match walk(types, error, *x) {
        Walk::Leaf => Walk::Leaf,
        x => w(Box::new(x)),
    };
    match types.get(t) {
        Type::Named(d) if !types.is_enum(t) && *d != error => Walk::Node(*d),
        Type::List(x) => inside(x, Walk::Each),
        Type::Option(x) => inside(x, Walk::Maybe),
        Type::Map(_, x) => inside(x, Walk::Values),
        Type::Tuple(xs) => {
            let ws: Vec<Walk> = xs.iter().map(|x| walk(types, error, *x)).collect();
            if ws.iter().all(|w| *w == Walk::Leaf) { Walk::Leaf } else { Walk::Parts(ws) }
        }
        _ => Walk::Leaf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn of_types() {
        let src = r#"
grammar T
type E = A | B
type X = N(int, List<X>) | O { r: Option<R>, e: E, t: (int, Map<string, R>) } | L(SyntaxError)
type R = { s: string, q: Option<(int, Q)> }
type Q = { r: Option<R>, m: Map<E, Option<int>> }
type P = { x: X }
extern make(int) -> List<R>
extern make_int(int) -> int
fn inner(xs: List<Option<float>>) -> List<Option<float>> = xs
token NUM(int) = /[0-9]+/ -> parse_int($text)
skip / /
start main
rule main = | n=NUM -> let _ = make(n) in let _ = inner([]) in let ys: List<bool> = [] in let k = make_int(len(ys)) in N(k, [])
"#;
        let (c, g) = crate::lower::tests::load(src).unwrap();
        let mut code = crate::lower::lower(&c, &g, false);
        let facts = facts(&c, &g, &mut code);
        let of = |name: &str| {
            let k = (0..facts.len()).find(|k| code.types.show(TyId(*k as u32)) == name).unwrap_or_else(|| panic!("no {}", name));
            &facts[k]
        };
        let which = |f: fn(&TypeFacts) -> bool| {
            let mut out: Vec<String> = (0..facts.len()).filter(|k| f(&facts[*k])).map(|k| code.types.show(TyId(k as u32))).collect();
            out.sort();
            out.join(" ")
        };
        // P is in no value, but it is declared. No variable is a `List<bool>`, but there is a literal
        assert!(facts.iter().all(|f| f.used));
        assert_eq!(which(|f| !f.public), "List<Option<float>> List<bool> Option<float> P bool float");
        assert_eq!(which(|f| f.scalar), "E bool float int loc string");
        assert_eq!(which(|f| f.nested_option), "Map<E, Option<int>>");
        assert_eq!(which(|f| f.by_value_cycle), "Q R");
        assert!(of("X").from_extern && of("P").from_extern && !of("SyntaxError").from_extern && !of("List<Option<float>>").from_extern);
        assert!(of("R").arena && of("string").arena && !of("E").arena && !of("Option<int>").arena);
        let def = |name: &str| code.types.defs.iter().position(|d| d.name == name).unwrap();
        let node = |name: &str| Box::new(Walk::Node(def(name)));
        assert_eq!(
            of("X").nodes,
            [
                vec![Walk::Leaf, Walk::Each(node("X"))],
                vec![Walk::Maybe(node("R")), Walk::Leaf, Walk::Parts(vec![Walk::Leaf, Walk::Values(node("R"))])],
                vec![Walk::Leaf],
            ]
        );
    }
}
