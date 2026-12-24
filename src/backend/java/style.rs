//! What the names of generated Java code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct JavaStyle {
    class: String,
    diagnostics: bool,
    runtime: Vec<String>,
}

impl JavaStyle {
    pub fn new(c: &Checked) -> JavaStyle {
        JavaStyle { class: class_name(&c.name), diagnostics: c.diagnostic_type.is_some(), runtime: runtime_types(c) }
    }
}

impl Style for JavaStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            What::Terminal(t) => (Scope::Free, format!("TOK_{}", t)),
            What::Type(t) => (Module, camel_case(t)),
            What::Ctor { name, kind, .. } => (Scope::Members, if kind == K::Enum { upper_snake(name) } else { name.into() }),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, lower_camel(f)),
            What::Feature(f) => (Module, camel_case(f)),
            What::FeatureValue { value, .. } => (Scope::Values, upper_snake(value)),
            What::TypePart { .. } | What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, lower_camel(x)),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { field, .. } => (Scope::LevelFields, lower_camel(field)),
            What::Start(r) => {
                let base = camel_case(r);
                (Scope::Free, if base.is_empty() { "Start".into() } else { base })
            }
            What::StartPart { start, part } => (Scope::Free, match part.strip_suffix("Tokens") {
                Some(p) => format!("{}{}Tokens", p, start),
                None => format!("{}{}", part, start),
            }),
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => {
                let mut out = strings(&[RESERVED, KEYWORDS]);
                out.extend(self.runtime.iter().cloned());
                out.push(self.class.clone());
                out.extend((1..=24).map(|n| format!("Tuple{}", n)));
                // The runtime's, without diagnostics
                out.extend((!self.diagnostics).then(|| "Diagnostic".to_string()));
                out
            }
            Scope::Members => {
                let mut out = strings(&[RESERVED, KEYWORDS]);
                out.extend(self.runtime.iter().cloned());
                out.push(self.class.clone());
                out
            }
            Scope::FeatureFields | Scope::Externs => strings(&[KEYWORDS, FIELD_RESERVED]),
            Scope::LevelFields => strings(&[KEYWORDS, FIELD_RESERVED, &["get", "set"]]),
            _ => vec![],
        }
    }

    fn syntax_error(&self) -> String {
        "SyntaxError".into()
    }

    fn field(&self, name: &str, own_loc: bool, auto_loc: bool) -> String {
        if own_loc { "loc".into() } else { Names::field_name(name, auto_loc) }
    }

    fn overloads(&self) -> bool {
        true
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "tryParse", "parseTokens", "tryParseTokens", "start"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &JavaStyle::new(c)), Names::new(c, g));
    crate::emit::names_tests::Now {
        terminals: old.term.clone(),
        types: old.ty.clone(),
        ctors: old.ctor.clone(),
        ctor_fields: &|t, k| Names::ctor_fields(c, t, k),
        record_fields: &|t| Names::record_fields(c, t),
        features: old.features.clone(),
        feature_types: old.feature_enum.iter().map(|f| f.0.clone()).collect(),
        levels: old.levels.clone(),
        generated: &|v| vec![generate(c, g, v)],
    }
    .compare(c, v, &n);
    assert_eq!(n.feature.iter().map(|f| f.values.clone()).collect::<Vec<_>>(), old.feature_enum.iter().map(|f| f.1.clone()).collect::<Vec<_>>());
    assert_eq!(n.externs, old.externs);
    assert_eq!(n.feature.iter().map(|f| f.field.clone()).collect::<Vec<_>>(), old.feature_fields);
}
