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
            What::States => (Module, "States".into()),
            What::State(h) => (Scope::States, lower_camel(h)),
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
        if name == "tag" { "tag_".into() } else { property(name) }
    }

    fn position(&self, k: usize) -> String {
        format!("_{}", k)
    }

    fn auto_loc(&self, taken: bool) -> String {
        if taken { "loc_" } else { "loc" }.into()
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "parseTokens", "start", "check", "toSexp"]
    }
}
