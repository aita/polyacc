//! What the names of generated Python code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct PythonStyle;

impl Style for PythonStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            What::Terminal(t) => (Scope::Terminals, t.into()),
            What::Type(t) => (Module, camel_case(t)),
            // A member of the type's class
            What::Ctor { name, kind: K::Enum, .. } => (Scope::Free, name.into()),
            What::Ctor { name, .. } => (Module, name.into()),
            What::CtorPart { ctor, .. } => (Module, format!("_mk_{}", ctor)),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, Names::field(f)),
            What::Feature(f) => (Module, camel_case(f)),
            What::FeatureValue { value, .. } => (Scope::Values, value.to_uppercase()),
            What::TypePart { .. } | What::DiagnosticPart(_) => return None,
            What::Fun(f) => (Module, format!("_fn_{}", f)),
            What::Extern(x) => (Scope::Externs, Names::field(x)),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { field, .. } => (Scope::LevelFields, Names::field(field)),
            What::Start(r) => (Scope::Free, snake_case(r)),
            What::StartPart { start, part } => (Scope::Free, match part.strip_suffix("_tokens") {
                Some(p) => format!("{}_{}_tokens", p, start),
                None => format!("{}_{}", part, start),
            }),
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => strings(&[RESERVED, KEYWORDS]),
            Scope::LevelFields => strings(&[&["get", "set"]]),
            _ => vec![],
        }
    }

    fn is_legal(&self, scope: Scope, name: &str) -> bool {
        !matches!(scope, Scope::Terminals | Scope::Values) || enum_member(name)
    }

    fn syntax_error(&self) -> String {
        "SyntaxErrorInfo".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        Names::field(name)
    }

    fn position(&self, k: usize) -> String {
        format!("_{}", k)
    }

    fn auto_loc(&self, taken: bool) -> String {
        if taken { "loc_" } else { "loc" }.into()
    }

    /// The setters of its slots
    fn ctor_parts(&self, kind: K) -> &'static [&'static str] {
        if kind == K::Enum { &[] } else { &["mk"] }
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "try_parse", "parse_tokens", "try_parse_tokens", "start"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &PythonStyle), Names::new(c, g));
    crate::emit::names_tests::Now {
        terminals: old.term.clone(),
        types: old.ty.clone(),
        ctors: old.ctor.clone(),
        ctor_fields: &|t, k| Names::ctor_fields(c, t, k),
        record_fields: &|t| Names::record_fields(c, t),
        features: old.features.clone(),
        feature_types: old.feature_enum.clone(),
        levels: old.levels.clone(),
        generated: &|v| vec![generate(c, g, v)],
    }
    .compare(c, v, &n);
    assert_eq!(n.funs, old.fun);
    for (i, t) in n.types.iter().enumerate() {
        let id = TypeId(i as u32);
        for (k, x) in t.ctors.iter().enumerate() {
            assert_eq!(x.auto_loc, Names::auto_loc(c, id, k));
            assert_eq!(x.parts.get("mk"), old.mk.get(&(id, k)));
        }
        if t.ctors.is_empty() {
            assert_eq!(t.record.parts.get("mk"), old.mk.get(&(id, 0)));
        }
    }
        // Maps count as open too, wherever they come from
        let mut code = crate::lower::lower(c, g, false);
        let facts = crate::ir::facts::facts(c, g, &mut code);
        let open = OpenTypes::new(c);
        fn has_map(c: &Checked, t: &Ty, seen: &mut Vec<Ty>) -> bool {
            if seen.contains(t) {
                return false;
            }
            seen.push(t.clone());
            matches!(t, Ty::Map(..)) || t.parts(&c.types).iter().any(|t| has_map(c, t, seen))
        }
        for t in crate::emit::names_tests::each_type(c, g) {
            let made = facts[code.types.of(&t).index()].from_extern;
            assert_eq!(made || has_map(c, &t, &mut vec![]), open.is_open(&t), "{:?}", t);
        }
}
