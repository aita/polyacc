//! What the names of generated Go code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct GoStyle {
    /// `TokNUM`, ..
    terminals: Vec<String>,
}

impl GoStyle {
    pub fn new(c: &Checked, g: &Grammar) -> GoStyle {
        GoStyle { terminals: terminal_idents(g, c).iter().map(|t| format!("Tok{}", t)).collect() }
    }
}

impl Style for GoStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            What::Terminal(t) => (Scope::Free, format!("Tok{}", t)),
            What::Type(t) => (Module, camel_case(t)),
            What::Ctor { name, .. } => (Module, name.into()),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, Names::field(f)),
            What::Feature(f) => (Module, camel_case(f)),
            What::FeatureValue { ty, value, .. } => (Module, format!("{}{}", ty, camel_case(value))),
            What::TypePart { .. } | What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, Names::field(x)),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { name, .. } => (Scope::LevelFields, camel_case(name)),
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
            Scope::Module => {}
            // Its methods
            Scope::LevelFields => return strings(&[&["Get", "Set"]]),
            _ => return vec![],
        }
        strings(&[RESERVED, KEYWORDS]).into_iter().chain(self.terminals.iter().cloned()).collect()
    }

    fn syntax_error(&self) -> String {
        "SyntaxError".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        Names::field(name)
    }

    fn position(&self, k: usize) -> String {
        format!("F{}", k)
    }

    fn auto_loc(&self, _taken: bool) -> String {
        "L".into()
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["Parse", "TryParse", "ParseTokens", "TryParseTokens", "Start", "Check"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &GoStyle::new(c, g)), Names::new(c, g));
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
        let mut code = crate::lower::lower(c, g, false);
        let facts = crate::ir::facts::facts(c, g, &mut code);
        let nested = crate::emit::names_tests::each_type(c, g).iter().any(|t| facts[code.types.of(t).index()].nested_option);
        assert_eq!(nested, crate::backend::effects_unsupported(c, "Go").is_empty() && !unsupported(c, g).is_empty());
}
