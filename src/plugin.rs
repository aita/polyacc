//! Backends added from outside polyacc.
//!
//! A backend implements `Backend`: from the IR of a spec (`ir::Ir`) it generates the files of a
//! parser. A third party builds its own polyacc binary with `cli::main_with`, which adds its
//! backends as targets to every command:
//!
//! ```text
//! mypolyacc build spec.polyacc -t mine -o out [--opt key=value]...
//! mypolyacc conformance --target mine
//! ```
//!
//! For `polyacc conformance`, a backend also writes a driver program (`Backend::driver`), which
//! runs test cases with the generated parser and prints what the cross-language tests compare
//! (docs/IR.md, "The conformance kit").

use crate::backend::OutputFile;
use crate::ir::Ir;
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

/// What `generate` is asked for
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The module name: the spec's name in snake_case (`calc`), as the built-in backends use it
    pub module: String,
    /// `--opt key=value` settings, in order (`--opt key` gives an empty value)
    pub options: Vec<(String, String)>,
}

impl Options {
    /// The value of an option, the last one given
    pub fn get(&self, key: &str) -> Option<&str> {
        self.options.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

/// A message of a backend (printed as `error: ...` or `warning: ...`)
#[derive(Clone, Debug)]
pub struct Problem {
    pub severity: Severity,
    pub message: String,
}

impl Problem {
    pub fn error(message: impl Into<String>) -> Problem {
        Problem { severity: Severity::Error, message: message.into() }
    }

    pub fn warning(message: impl Into<String>) -> Problem {
        Problem { severity: Severity::Warning, message: message.into() }
    }
}

/// The output of `generate`
#[derive(Default)]
pub struct Generated {
    /// Files to write, with paths relative to the output directory (no `..`, not absolute)
    pub files: Vec<OutputFile>,
    /// Warnings to print
    pub warnings: Vec<Problem>,
}

/// A driver program for the conformance kit
#[derive(Default)]
pub struct Driver {
    /// Files written beside the generated parser (same path rules)
    pub files: Vec<OutputFile>,
    /// Commands run in the directory, in order, before the driver (compiling it, say)
    pub build: Vec<Vec<String>>,
    /// The command that runs the driver; the path of the cases file is added as its last argument
    pub run: Vec<String>,
}

/// Why a backend gives no driver
#[derive(Clone, Debug)]
pub enum NoDriver {
    /// Skip this spec, reported as skipped with the reason (e.g. an extern the backend has no
    /// implementation of)
    Skip(String),
    /// A failure
    Error(String),
}

/// A code generator for a target language. (`Send + Sync`: `main_with` runs the command line on
/// a thread with a large stack.)
pub trait Backend: Send + Sync {
    /// The target's name (`polyacc build -t <name>`)
    fn name(&self) -> &str;

    /// A one-line description for the usage text
    fn description(&self) -> &str {
        ""
    }

    /// Whether the target takes `--opt key=value` (checked before `generate`, which gets the
    /// accepted options in `Options::options`). The default takes none.
    fn check_option(&self, key: &str, value: &str) -> Result<(), String> {
        let _ = value;
        Err(unknown_option(key, self.name()))
    }

    /// Whether the backend generates parsers with effects, handlers and guarded terminals
    /// (`Ir::effects`, `handlers`, `guards`, `Table::classify`). If not, which is the default,
    /// polyacc refuses such specs before calling `generate`.
    fn supports_effects(&self) -> bool {
        false
    }

    /// Generate the parser of a spec. An error fails `polyacc build` without writing anything.
    fn generate(&self, ir: &Ir, opts: &Options) -> Result<Generated, Vec<Problem>>;

    /// For `polyacc conformance`: a driver program that follows the driver protocol of
    /// docs/IR.md, for the parser `generate` writes in the same directory. `spec` is the file
    /// stem of the conformance spec (`calc`, `strs`, ...), which tells which extern
    /// implementations the driver must supply (docs/IR.md lists them). The default has none.
    fn driver(&self, ir: &Ir, opts: &Options, spec: &str) -> Result<Driver, NoDriver> {
        let _ = (ir, opts, spec);
        Err(NoDriver::Error(format!("the `{}` backend has no conformance driver", self.name())))
    }
}

/// `dir/rel`, if `rel` is a relative path that stays inside `dir`
pub fn safe_path(dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if rel.is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Err(format!("the backend asked to write `{}`, which is not a relative path inside the output directory", rel));
    }
    Ok(dir.join(p))
}

/// Write files under `dir`, creating directories; the paths are checked first, so nothing is
/// written if one is bad. Returns the paths written.
pub fn write_files(dir: &Path, files: &[OutputFile]) -> Result<Vec<PathBuf>, String> {
    let paths = files.iter().map(|f| safe_path(dir, &f.path)).collect::<Result<Vec<_>, _>>()?;
    for (p, f) in paths.iter().zip(files) {
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {}", parent.display(), e))?;
        }
        crate::files::write(p, &f.contents).map_err(|e| format!("cannot write {}: {}", p.display(), e))?;
    }
    Ok(paths)
}

/// `--opt key=value` arguments, for built-in and added targets alike: each must have the form
/// `key=value`, and `accept(key, value)` must take it (it returns the error for an unknown key or
/// value). Options are applied in order.
pub fn parse_opts(raw: &[String], mut accept: impl FnMut(&str, &str) -> Result<(), String>) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for o in raw {
        let Some((k, v)) = o.split_once('=') else { return Err(format!("--opt takes <key>=<value>, not `{}`", o)) };
        accept(k, v)?;
        out.push((k.to_string(), v.to_string()));
    }
    Ok(out)
}

/// The error for an option a target does not have
pub fn unknown_option(key: &str, target: &str) -> String {
    format!("unknown option `{}` for --target {}", key, target)
}

/// Why a backend cannot generate the parser of a spec with effects, if it cannot
pub fn effects_problem(b: &dyn Backend, c: &crate::elab::Checked) -> Option<String> {
    if b.supports_effects() {
        return None;
    }
    crate::backend::effects_unsupported(c, b.name()).pop()
}

/// `polyacc build -t <backend>`: generate with an added backend and write the files.
pub fn build(
    b: &dyn Backend,
    c: &crate::elab::Checked,
    g: &crate::grammar::Grammar,
    mut v: crate::grammar::Variants,
    messages: Option<&str>,
    opts: &[String],
    out_dir: &str,
) -> ExitCode {
    let options = match parse_opts(opts, |k, v| b.check_option(k, v)) {
        Ok(o) => o,
        Err(e) => {
            crate::report!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    if let Some(e) = effects_problem(b, c) {
        crate::report!("error: {}", e);
        return ExitCode::from(1);
    }
    if let Some(mp) = messages {
        let msrc = match std::fs::read_to_string(mp) {
            Ok(s) => s,
            Err(e) => {
                crate::report!("error: cannot read {}: {}", mp, e);
                return ExitCode::from(2);
            }
        };
        let (warnings, errors) = crate::apply_messages(c, g, &mut v, mp, &msrc);
        for w in warnings.iter().chain(&errors) {
            crate::report!("{}", w);
        }
        if !errors.is_empty() {
            return ExitCode::from(1);
        }
    }
    let ir = crate::ir::build(c, g, &v);
    let opts = Options { module: ir.module.clone(), options };
    let show = |p: &Problem| crate::report!("{}: {}: {}", b.name(), if p.severity == Severity::Error { "error" } else { "warning" }, p.message);
    match b.generate(&ir, &opts) {
        Err(problems) => {
            for p in &problems {
                show(p);
            }
            if !problems.iter().any(|p| p.severity == Severity::Error) {
                crate::report!("{}: error: the backend failed without saying why", b.name());
            }
            ExitCode::from(1)
        }
        Ok(out) => {
            for p in &out.warnings {
                show(p);
            }
            match write_files(Path::new(out_dir), &out.files) {
                Ok(paths) => {
                    for p in paths {
                        crate::report!("wrote {}", p.display());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    crate::report!("error: {}", e);
                    ExitCode::from(2)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_stay_inside() {
        let d = Path::new("out");
        assert!(safe_path(d, "a/b.py").is_ok());
        assert!(safe_path(d, "./a.py").is_ok());
        for bad in ["", "../a", "a/../../b", "/etc/passwd", "a/.."] {
            assert!(safe_path(d, bad).is_err(), "{}", bad);
        }
    }
}
