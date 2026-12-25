//! What the names of generated Rust code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct RustStyle;

impl Style for RustStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        // For a name without letters
        let or_t = |s: String| if s.is_empty() { "T".into() } else { s };
        Some(match what {
            What::Terminal(t) => (Scope::Terminals, format!("TOK_{}", t.to_ascii_uppercase())),
            What::Type(t) => (Module, or_t(camel_case(t))),
            What::TypePart { ty, part, .. } => (Module, format!("{}{}", ty, part)),
            What::Ctor { name, .. } => (Scope::Cases, if KEYWORDS.contains(&name) { format!("{}_", name) } else { name.into() }),
            What::States => (Module, "States".into()),
            What::State(h) => (Scope::States, field(h)),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, field(f)),
            What::Feature(f) => (Module, or_t(camel_case(f))),
            What::FeatureValue { value, .. } => {
                let v = crate::backend::value_name(value);
                (Scope::Values, if KEYWORDS.contains(&v.as_str()) { format!("{}_", v) } else { v })
            }
            What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, field(x)),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { field: f, .. } => (Scope::LevelFields, field(f)),
            What::Start(r) => (Scope::Free, snake_case(r)),
            What::StartPart { start, part } => (Scope::Free, match part.strip_suffix("_tokens") {
                Some(p) => format!("{}_{}_tokens", p, start),
                None => format!("{}_{}", part, start),
            }),
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        if scope == Scope::Module { strings(&[RESERVED_TYPES, KEYWORDS, &runtime_types()]) } else { vec![] }
    }

    fn syntax_error(&self) -> String {
        "ErrorValue".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        field(name)
    }

    /// The enum of a variant's constructors, what a handle points to
    fn type_parts(&self, kind: K) -> &'static [&'static str] {
        match kind {
            K::Enum => &[],
            K::Variant => &["Kind", "Node"],
            K::Record => &["Data"],
        }
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "parse_tokens", "start"]
    }
}
