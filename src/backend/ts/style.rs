//! What the names of generated TypeScript code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct TsStyle;

impl Style for TsStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            What::Terminal(t) => (Scope::Free, t.into()),
            What::Type(t) => (Module, camel_case(t)),
            // The value of an enum is a string
            What::Ctor { name, kind: K::Enum, .. } => (Scope::Free, name.into()),
            What::Ctor { name, .. } => (Module, name.into()),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, property(f)),
            What::Feature(f) => (Module, camel_case(f)),
            What::FeatureValue { value, .. } => (Scope::Free, value.into()),
            What::TypePart { .. } | What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, x.into()),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { field, .. } => (Scope::LevelFields, lower_camel(field)),
            What::Start(r) => {
                let base = camel_case(r);
                (Scope::Free, if base.is_empty() { "Start".into() } else { base })
            }
            What::StartPart { start, part } => (Scope::Start, match part.strip_suffix("Tokens") {
                Some(p) => format!("{}{}Tokens", p, start),
                None => format!("{}{}", part, start),
            }),
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => strings(&[RESERVED, KEYWORDS, &["tokenize", "toSexp", "diagnosticInfo"]]),
            // In an interface, `new(..): T` is a constructor
            Scope::Externs => strings(&[&["__proto__", "new"]]),
            Scope::LevelFields => strings(&[&["get", "set"]]),
            _ => vec![],
        }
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

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "tryParse", "parseTokens", "tryParseTokens", "start", "check", "toSexp"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &TsStyle), Names::new(c, g));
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
    for (i, t) in n.types.iter().enumerate() {
        for (k, x) in t.ctors.iter().enumerate() {
            assert_eq!(x.auto_loc, Names::auto_loc(c, TypeId(i as u32), k));
        }
    }
        // The lists that no host sees
        let mut code = crate::lower::lower(c, g, false);
        let facts = crate::ir::facts::facts(c, g, &mut code);
        for t in &old.linked {
            let id = code.types.of(t);
            // The code need not use it any more: `concat([s, t])` makes no list there
            assert!(facts.get(id.index()).is_none_or(|f| !f.public), "{:?}", t);
        }
        for (k, f) in facts.iter().enumerate() {
            let id = crate::ir::code::TyId(k as u32);
            if f.used && !f.public && matches!(code.types.get(id), crate::ir::code::Type::List(_)) {
                assert!(old.linked.iter().any(|t| code.types.of(t) == id), "{}", code.types.show(id));
            }
        }
}
