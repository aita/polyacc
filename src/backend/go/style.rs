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

/// An exported field. `L` and `Location` belong to every node
fn field(name: &str) -> String {
    let f = camel_case(name);
    let f = if f.is_empty() || f.starts_with(|c: char| c.is_ascii_digit()) { format!("F{}", f) } else { f };
    if f == "L" || f == "Location" { format!("{}_", f) } else { f }
}

impl Style for GoStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            What::Terminal(t) => (Scope::Free, format!("Tok{}", t)),
            What::Type(t) => (Module, camel_case(t)),
            What::Ctor { name, .. } => (Module, name.into()),
            What::States => (Module, "States".into()),
            What::State(h) => (Scope::States, field(h)),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, field(f)),
            What::Feature(f) => (Module, camel_case(f)),
            What::FeatureValue { ty, value, .. } => (Module, format!("{}{}", ty, camel_case(value))),
            What::TypePart { .. } | What::CtorPart { .. } | What::DiagnosticPart(_) | What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, field(x)),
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
        field(name)
    }

    fn position(&self, k: usize) -> String {
        format!("F{}", k)
    }

    fn auto_loc(&self, _taken: bool) -> String {
        "L".into()
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["Parse", "ParseTokens", "Start", "Check"]
    }
}
