//! What the names of generated C code look like (`crate::emit::names`).

use super::*;
use crate::emit::names::{Kind as K, Scope, Style, What};

fn strings(lists: &[&[&str]]) -> Vec<String> {
    lists.iter().flat_map(|l| l.iter()).map(|s| s.to_string()).collect()
}
pub struct CStyle {
    camel: String,
    lower: String,
    upper: String,
    runtime: Vec<String>,
}

impl CStyle {
    pub fn new(c: &Checked) -> CStyle {
        let s = camel_case(&file_base(&c.name));
        let camel = if s.is_empty() || s.starts_with(|ch: char| ch.is_ascii_digit()) { format!("P{}", s) } else { s };
        let lower = format!("{}_", snake_case(&camel));
        let mut out = CStyle { upper: lower.to_ascii_uppercase(), camel, lower, runtime: vec![] };
        out.runtime = runtime_names(&out.camel, &out.lower, &out.upper).into_iter().collect();
        out
    }
}

impl Style for CStyle {
    fn name(&self, what: What) -> Option<(Scope, String)> {
        use Scope::Module;
        let snake = |s: &str| c_ident(&snake_case(s));
        let up = |s: &str| c_ident(s).to_ascii_uppercase();
        let (cm, lo, hi) = (&self.camel, &self.lower, &self.upper);
        Some(match what {
            What::Terminal(t) => (Module, format!("{}TOK_{}", hi, t)),
            What::Type(t) => (Module, format!("{}{}", cm, camel_case(&snake(t)))),
            What::TypePart { ty, part: "tag", .. } => (Module, format!("{}Tag", ty)),
            What::TypePart { spec, part: "sexp", .. } => (Module, format!("{}sexp_{}", lo, snake(spec))),
            What::TypePart { spec, .. } => (Module, format!("{}{}_new", lo, snake(spec))),
            What::Ctor { spec_ty, name, .. } => (Module, format!("{}{}_{}", hi, snake(spec_ty).to_ascii_uppercase(), up(name))),
            What::CtorPart { name, part: "member", .. } => (Scope::Free, c_field(&snake_case(&c_ident(name)))),
            What::CtorPart { spec_ty, name, .. } => (Module, format!("{}{}_{}", lo, snake(spec_ty), snake_case(&c_ident(name)))),
            What::Features => (Module, format!("{}Features", cm)),
            What::FeatureField(f) => (Scope::Free, c_field(f)),
            What::Feature(f) => (Module, format!("{}{}", cm, camel_case(f))),
            What::FeatureValue { feature, value, .. } => (Module, format!("{}{}_{}", hi, up(feature), up(value))),
            What::Fun(_) => return None,
            What::Extern(x) => (Scope::Externs, c_field(x)),
            What::Levels => (Module, format!("{}Levels", cm)),
            What::LevelField { field, .. } => (Scope::Free, c_field(field)),
            What::DiagnosticPart(p) => (Module, format!("{}{}", lo, p)),
            What::Start(r) => (Scope::Free, c_ident(r)),
            What::StartPart { start, part } => {
                let name = match part {
                    "result" => format!("{}{}Result", cm, camel_case(start)),
                    "parse_tokens" => format!("{}parse_{}_tokens", lo, start),
                    "try_parse_tokens" => format!("{}try_parse_{}_tokens", lo, start),
                    "sexp" => format!("{}sexp_start_{}", lo, start),
                    part => format!("{}{}_{}", lo, part, start),
                };
                (Module, name)
            }
        })
    }

    fn reserved(&self, scope: Scope) -> Vec<String> {
        match scope {
            Scope::Module => self.runtime.iter().cloned().chain(strings(&[KEYWORDS])).collect(),
            Scope::Externs => vec!["ctx".into()],
            _ => vec![],
        }
    }

    fn syntax_error(&self) -> String {
        format!("{}SyntaxError", self.camel)
    }

    fn field(&self, name: &str, _own_loc: bool, _auto_loc: bool) -> String {
        c_field(name)
    }

    fn ctors_with_type(&self) -> bool {
        true
    }

    fn type_parts(&self, kind: K) -> &'static [&'static str] {
        match kind {
            K::Enum => &["sexp"],
            K::Variant => &["tag", "sexp"],
            K::Record => &["sexp", "new"],
        }
    }

    /// The constant of its tag is the constructor's name
    fn ctor_parts(&self, kind: K) -> &'static [&'static str] {
        if kind == K::Variant { &["member", "new"] } else { &[] }
    }

    fn diagnostic_parts(&self) -> &'static [&'static str] {
        &["diagnostics", "diagnostic_info"]
    }

    fn start_parts(&self) -> &'static [&'static str] {
        &["result", "parse", "try_parse", "parse_tokens", "try_parse_tokens", "start", "sexp", "check"]
    }
}

/// Whether these are the names that this backend has now, with `Names`
#[cfg(test)]
pub fn check(c: &Checked, g: &Grammar, v: Option<&Variants>) {
    let (n, old) = (crate::emit::names(c, g, &CStyle::new(c)), Names::new(c, g));
    for (i, t) in n.types.iter().enumerate().filter(|(i, _)| *i != c.syntax_error_type.0 as usize) {
        let part = |p: &str| t.parts.get(p).cloned().unwrap_or_default();
        assert_eq!([part("tag"), part("sexp"), part("new")], [old.tag_ty[i].clone(), old.sexp_fn[i].clone(), old.new_fn[i].clone()]);
        for (k, x) in t.ctors.iter().enumerate() {
            let id = (TypeId(i as u32), k);
            assert_eq!(x.parts.get("member"), old.ctor_member.get(&id));
            assert_eq!(x.parts.get("new"), old.ctor_fn.get(&id));
        }
    }
    if !c.diagnostics.is_empty() {
        assert_eq!([&n.diagnostic_parts["diagnostics"], &n.diagnostic_parts["diagnostic_info"]], [&old.diag_table, &old.diag_info]);
    }
    crate::emit::names_tests::Now {
        terminals: old.term.clone(),
        types: old.ty.clone(),
        ctors: old.ctor_const.clone(),
        ctor_fields: &|t, k| Names::ctor_fields(c, t, k),
        record_fields: &|t| Names::record_fields(c, t),
        features: old.features.clone(),
        feature_types: old.feature_enum.iter().map(|f| f.0.clone()).collect(),
        levels: old.levels.clone(),
        generated: &|v| generate(c, g, v),
    }
    .compare(c, v, &n);
    assert_eq!(n.externs, old.externs);
    assert_eq!(n.feature.iter().map(|f| f.values.clone()).collect::<Vec<_>>(), old.feature_enum.iter().map(|f| f.1.clone()).collect::<Vec<_>>());
}
