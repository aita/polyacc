//! The names of the module, package, class or namespace of the output, given with `--opt`. Without them, the
//! names come from the grammar's.

use super::{cpp, go, java, ocaml, python, rust};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutputNames {
    /// The files' name without the extension (Python, Rust, OCaml, TypeScript, C, C++), and with it the module's
    pub module: Option<String>,
    /// Go, Java: the package
    pub package: Option<String>,
    /// Java
    pub class: Option<String>,
    /// C++: `acme::notes`
    pub namespace: Option<String>,
    /// C: what the names start with, without the last `_`
    pub prefix: Option<String>,
    /// The types that the host's code has already (`--types`), for the targets that take them from here
    pub types: Option<crate::host::HostTypes>,
}

impl OutputNames {
    /// Take the option of a target. `None`: the target has no such option for a name.
    pub fn set(&mut self, target: &str, key: &str, value: &str) -> Option<Result<(), String>> {
        let keyword = |words: &[&str], s: &str| words.contains(&s);
        let (slot, ok, what) = match (target, key) {
            ("python" | "py", "module") => (&mut self.module, ident(value) && python::module_ok(value), "a Python name that is no keyword nor a module that Python itself needs"),
            ("rust" | "rs", "module") => (&mut self.module, ident(value) && !keyword(rust::KEYWORDS, value), "a Rust name that is no keyword"),
            ("ocaml" | "ml", "module") => (
                &mut self.module,
                ident(value) && !value.starts_with('_') && !keyword(ocaml::STDLIB_MODULES, &uncapitalized(value)),
                "a name that starts with a letter and is not that of a module of the standard library",
            ),
            ("ts" | "typescript", "module") => (
                &mut self.module,
                !value.is_empty() && !value.starts_with('-') && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
                "of letters, digits, `_` and `-`",
            ),
            ("c" | "cpp" | "c++", "module") => (&mut self.module, ident(value), "of letters, digits and `_`"),
            ("c", "prefix") => (
                &mut self.prefix,
                ident(value) && value.starts_with(|c: char| c.is_ascii_lowercase()) && !value.ends_with('_') && !value.contains("__")
                    && value == value.to_ascii_lowercase() && value != "ty" && !value.starts_with("ty_"),
                "of small letters, digits and `_`, without a `_` at the end (it is added), and not `ty`",
            ),
            ("cpp" | "c++", "namespace") => (
                &mut self.namespace,
                !value.starts_with("std::") && !cpp::is_global(value.split("::").next().unwrap_or("")) && value.split("::").all(|s| ident(s) && s != "std" && !s.starts_with("ty_") && !keyword(cpp::KEYWORDS, s)),
                "a namespace such as `acme::notes`, not a name that the C library has",
            ),
            ("go", "package") => (&mut self.package, ident(value) && value != "_" && !keyword(go::KEYWORDS, value), "a Go name that is no keyword"),
            ("java", "package") => (
                &mut self.package,
                !value.starts_with("java.") && value.split('.').all(|s| ident(s) && s != "java" && s != "_" && !keyword(java::KEYWORDS, s)),
                "a package such as `com.example.notes`",
            ),
            ("java", "class") => (&mut self.class, ident(value) && java::class_name(value) == value, "a class name in CamelCase that Java and the parser do not use"),
            _ => return None,
        };
        if !ok {
            return Some(Err(format!("--opt {}: `{}` must be {}", key, value, what)));
        }
        *slot = Some(value.to_string());
        Some(Ok(()))
    }
}

fn ident(s: &str) -> bool {
    s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn uncapitalized(s: &str) -> String {
    s[..1].to_ascii_lowercase() + &s[1..]
}
