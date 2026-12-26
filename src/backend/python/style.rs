//! What the names of generated Python code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}

pub struct PythonStyle {
    /// Whether the runtime has the class `Some`
    pub some: bool,
    /// A plain module (see `plain`), with the wrappers `V_...`
    pub plain: bool,
}

impl Style for PythonStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        Some(match what {
            // (In a class `__x` and `__x__` are special, and some compilers refuse them)
            What::Terminal(t) if self.plain && t.starts_with("__") => (Scope::Terminals, format!("_{}", t.trim_start_matches('_'))),
            What::Terminal(t) => (Scope::Terminals, t.into()),
            What::Type(t) => (Module, camel_case(t)),
            // A member of the type's class
            What::Ctor { name, kind: K::Enum, .. } => (Scope::Free, name.into()),
            What::Ctor { name, .. } => (Module, name.into()),
            What::CtorPart { ctor, .. } => (Module, format!("_mk_{}", ctor)),
            What::States => (Module, "States".into()),
            What::State(h) => (Scope::States, super::field(&snake_case(h))),
            What::Features => (Module, "Features".into()),
            What::FeatureField(f) => (Scope::FeatureFields, super::field(f)),
            What::Feature(f) => (Module, camel_case(f)),
            What::FeatureValue { value, .. } => (Scope::Values, value.to_uppercase()),
            What::TypePart { .. } | What::DiagnosticPart(_) => return None,
            What::Fun(f) => (Module, format!("_fn_{}", f)),
            What::Extern(x) => (Scope::Externs, super::field(x)),
            What::Levels => (Module, "Levels".into()),
            What::LevelField { field, .. } => (Scope::LevelFields, super::field(field)),
            What::Start(r) => (Scope::Free, snake_case(r)),
            What::StartPart { start, part } => (Scope::Free, match part.strip_suffix("_tokens") {
                Some(p) => format!("{}_{}_tokens", p, start),
                None => format!("{}_{}", part, start),
            }),
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => strings(&[RESERVED, KEYWORDS, if self.some { &["Some"] } else { &[] }, if self.plain { &["Value"] } else { &[] }]),
            Scope::LevelFields => strings(&[&["get", "set"]]),
            _ => vec![],
        }
    }

    fn is_legal(&self, scope: Scope, name: &str) -> bool {
        if self.plain && matches!(scope, Scope::Module) && (name.starts_with("V_") || name.starts_with("Map_") && !name.ends_with('_') || name.starts_with("_p_")) {
            return false;
        }
        !matches!(scope, Scope::Terminals | Scope::Values) || enum_member(name)
    }

    fn syntax_error(&self) -> String {
        "SyntaxErrorInfo".into()
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        // (A compiler may take `dataclasses.field` for this one in the class)
        if self.plain && name == "field" {
            return "field_".into();
        }
        super::field(name)
    }

    fn position(&self, k: usize) -> String {
        format!("_{}", k)
    }

    fn auto_loc(&self, taken: bool) -> String {
        if taken { "loc_" } else { "loc" }.into()
    }

    /// The setters of its slots
    fn ctor_parts(&self, kind: K) -> &'static [&'static str] {
        if kind == K::Enum { &[] } else { &["mk"] }
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["parse", "parse_tokens", "start"]
    }
}
