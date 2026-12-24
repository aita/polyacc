//! What the names of generated C++ code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct CppStyle {
    setters: Vec<String>,
}

impl CppStyle {
    pub fn new(c: &Checked) -> CppStyle {
        CppStyle { setters: feature_setters(c).into_iter().collect() }
    }
}

impl Style for CppStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            What::Terminal(t) => (Module, format!("TOK_{}", t)),
            What::Type(t) => (Module, ident(t)),
            What::Ctor { name, .. } => (Scope::Members, ident(name)),
            What::Features => (Scope::Free, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, field(f)),
            What::Feature(f) => (Module, camel_case(&ident(f))),
            What::FeatureValue { value, .. } => {
                let v = camel_case(&ident(value));
                (Scope::Values, if v.is_empty() || v.starts_with(|c: char| c.is_ascii_digit()) { format!("V{}", v) } else { v })
            }
            What::TypePart { .. } | What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, field(x)),
            What::Levels => (Scope::Free, "Levels".into()),
            What::LevelField { field: f, .. } => (Scope::LevelFields, field(f)),
            What::Start(r) => (Scope::Free, ident(r)),
            What::StartPart { start, part } => {
                let name = match part {
                    "parse_or_throw" => format!("parse_{}_or_throw", start),
                    "parse_tokens" => format!("parse_{}_tokens", start),
                    "try_parse_tokens" => format!("try_parse_{}_tokens", start),
                    part => format!("{}_{}", part, start),
                };
                (Module, name)
            }
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => {
                let more = ["Value", "Externs", "Features", "Levels", "DIAGNOSTICS", "diagnostic_index", "diagnostic_info", "tokenize", "Kind", "TyNode"];
                runtime_names().into_iter().chain(strings(&[KEYWORDS, &more])).collect()
            }
            Scope::Members => strings(&[KEYWORDS, &["Kind", "TyNode", "Arena", "kind", "loc", "is", "as", "get_if", "index", "with_loc", "node_"]]),
            Scope::Values => strings(&[KEYWORDS]),
            Scope::FeatureFields => self.setters.clone(),
            Scope::Externs => vec!["Externs".into()],
            Scope::LevelFields => strings(&[&["get", "set"]]),
            _ => vec![],
        }
    }

    fn syntax_error(&self) -> String {
        "ErrorValue".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        field(name)
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "parse_or_throw", "try_parse", "parse_tokens", "try_parse_tokens", "start", "check"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &CppStyle::new(c)), Names::new(c, g));
    crate::emit::names_tests::Now {
        terminals: old.term.clone(),
        types: old.ty.clone(),
        ctors: old.ctor.clone(),
        ctor_fields: &|t, k| Names::ctor_fields(c, t, k),
        record_fields: &|t| Names::record_fields(c, t),
        features: if c.features.is_empty() { String::new() } else { "Features".into() },
        feature_types: old.feature_enum.iter().map(|f| f.0.clone()).collect(),
        levels: if c.diagnostics.is_empty() { String::new() } else { "Levels".into() },
        generated: &|v| generate(c, g, v),
    }
    .compare(c, v, &n);
    assert_eq!(n.feature.iter().map(|f| f.values.clone()).collect::<Vec<_>>(), old.feature_enum.iter().map(|f| f.1.clone()).collect::<Vec<_>>());
    assert_eq!(n.externs, old.externs);
    assert_eq!(n.feature.iter().map(|f| f.field.clone()).collect::<Vec<_>>(), old.feature_field);
        let mut code = crate::lower::lower(c, g, false);
        let facts = crate::ir::facts::facts(c, g, &mut code);
        assert_eq!(facts.iter().any(|f| f.by_value_cycle), record_order(c).is_err());
}
