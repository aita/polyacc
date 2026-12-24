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
