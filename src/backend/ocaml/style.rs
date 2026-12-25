//! What the names of generated OCaml code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct OcamlStyle;

impl Style for OcamlStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        // Types; the runtime's start with `ty_`
        let ty = |s: String| {
            let s = ident_ok(&s);
            if s.starts_with("ty_") || s.starts_with('_') { format!("u{}", s) } else { s }
        };
        Some(match what {
            What::Terminal(t) => (Scope::Terminals, format!("tok_{}", t.to_ascii_lowercase())),
            What::Type(t) => (Module, ty(snake_case(t).to_ascii_lowercase())),
            What::TypePart { ty, .. } => (Module, format!("{}_kind", ty)),
            What::Ctor { name, .. } => (Scope::Ctors, ident_ok(name)),
            What::States => (Module, ty("states".into())),
            What::State(h) => (Scope::States, field(&snake_case(h).to_ascii_lowercase())),
            What::Features => (Scope::Free, "features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, field(f)),
            What::Feature(f) => (Module, ty(snake_case(f))),
            What::FeatureValue { value, .. } => (Scope::Values, format!("`{}", crate::backend::value_name(value))),
            What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, field(x)),
            What::Levels => (Scope::Free, "levels".into()),
            What::LevelField { field: f, .. } => (Scope::LevelFields, field(f)),
            What::Start(r) => (Scope::Free, ident_ok(r).to_ascii_lowercase()),
            What::StartPart { start, part } => (Scope::Free, match part.strip_suffix("_tokens") {
                Some(p) => format!("{}_{}_tokens", p, start),
                None => format!("{}_{}", part, start),
            }),
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => strings(&[RESERVED_TYPES, KEYWORDS]),
            Scope::Ctors => strings(&[RESERVED_CTORS]),
            _ => vec![],
        }
    }

    fn skipped(&self) -> &'static [&'static str] {
        &["skipped_text", "skipped_list"]
    }

    fn syntax_error(&self) -> String {
        "syntax_error".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        field(name)
    }

    /// The type of a variant's constructors
    fn type_parts(&self, kind: K) -> &'static [&'static str] {
        if kind == K::Variant { &["kind"] } else { &[] }
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "parse_tokens", "start"]
    }
}
