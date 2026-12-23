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
            What::Features => (Scope::Free, "features".into()),
            What::FeatureField(f) => (Scope::Free, Names::field(f)),
            What::Feature(f) => (Module, ty(snake_case(f))),
            What::FeatureValue { value, .. } => (Scope::Free, format!("`{}", camel_case(value))),
            What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Free, Names::field(x)),
            What::Levels => (Scope::Free, "levels".into()),
            What::LevelField { field, .. } => (Scope::Free, Names::field(field)),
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

    fn syntax_error(&self) -> String {
        "syntax_error".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        Names::field(name)
    }

    /// The type of a variant's constructors
    fn type_parts(&self, kind: K) -> &'static [&'static str] {
        if kind == K::Variant { &["kind"] } else { &[] }
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "try_parse", "parse_tokens", "try_parse_tokens", "start"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &OcamlStyle), Names::new(c, g));
    crate::emit::names_tests::Now {
        terminals: old.term.clone(),
        types: old.ty.clone(),
        ctors: old.ctor.clone(),
        ctor_fields: &|t, k| match &c.types.ctor(t, k).payload {
            Payload::Record(fs) => fs.iter().map(|f| Names::field(&f.name)).collect(),
            p => (0..p.tys().len()).map(|i| format!("f{}", i)).collect(),
        },
        record_fields: &|t| Names::record_fields(c, t),
        features: if c.features.is_empty() { String::new() } else { "features".into() },
        feature_types: old.feature_ty.clone(),
        levels: if c.diagnostics.is_empty() { String::new() } else { "levels".into() },
        generated: &|v| vec![generate(c, g, v)],
    }
    .compare(c, v, &n);
    for (i, t) in n.types.iter().enumerate() {
        assert_eq!(t.parts.get("kind").cloned().unwrap_or_default(), old.kind_ty[i]);
    }
}
