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
            What::Ctor { name, .. } => (Scope::Free, if KEYWORDS.contains(&name) { format!("{}_", name) } else { name.into() }),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::Free, Names::field(f)),
            What::Feature(f) => (Module, or_t(camel_case(f))),
            What::FeatureValue { value, .. } => (Scope::Free, camel_case(value)),
            What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Free, Names::field(x)),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { field, .. } => (Scope::Free, Names::field(field)),
            What::Start(r) => (Scope::Free, module_name(r)),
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
        Names::field(name)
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
        &["parse", "try_parse", "parse_tokens", "try_parse_tokens", "start"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &RustStyle), Names::new(c, g));
    crate::emit::names_tests::Now {
        terminals: old.term.clone(),
        types: old.ty.clone(),
        ctors: old.ctor.clone(),
        ctor_fields: &|t, k| match &c.types.ctor(t, k).payload {
            Payload::Record(fs) => fs.iter().map(|f| Names::field(&f.name)).collect(),
            p => (0..p.tys().len()).map(|i| format!("f{}", i)).collect(),
        },
        record_fields: &|t| Names::record_fields(c, t),
        features: old.features.clone(),
        feature_types: old.feature_enum.clone(),
        levels: old.levels.clone(),
        generated: &|v| vec![generate(c, g, v)],
    }
    .compare(c, v, &n);
    for (i, t) in n.types.iter().enumerate() {
        assert_eq!(t.parts.get("Kind").or(t.parts.get("Data")).cloned().unwrap_or_default(), old.inner[i]);
        assert_eq!(t.parts.get("Node").cloned().unwrap_or_default(), old.node[i]);
    }
        let mut code = crate::lower::lower(c, g, false);
        let facts = crate::ir::facts::facts(c, g, &mut code);
        for t in crate::emit::names_tests::each_type(c, g) {
            assert_eq!(facts[code.types.of(&t).index()].arena, old.has_lt(&t), "{:?}", t);
        }
}
