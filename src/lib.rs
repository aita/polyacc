//! polyacc: generates parsers (Python, Go, Rust and C) from a spec of typed ADTs and a grammar.
//!
//! Pipeline: parse the spec -> semantic checks (types, actions, grammar) -> lexer DFA -> grammar expansion and LALR(1) -> code generation.

pub mod ast;
pub mod backend;
pub mod diag;
pub mod elab;
pub mod grammar;
pub mod lexer;
pub mod lexgen;
pub mod parser;
pub mod span;

use diag::Diagnostics;
use span::SourceFile;

pub struct CheckOutput {
    pub file: SourceFile,
    pub diags: Diagnostics,
    /// Some if there were no errors
    pub checked: Option<elab::Checked>,
    /// Expanded grammar and LALR(1) table (Some if there were no errors)
    pub grammar: Option<(grammar::Grammar, grammar::lalr::Tables)>,
}

/// Check a spec file.
pub fn check(name: &str, src: &str) -> CheckOutput {
    let file = SourceFile::new(name, src);
    let mut diags = Diagnostics::new();
    let toks = lexer::lex(&file.src, &mut diags);
    let spec = parser::parse(toks, &mut diags);
    let mut checked = None;
    let mut gram = None;
    // Syntax errors would cascade into name-resolution errors, so skip semantic checks.
    if let (Some(spec), false) = (&spec, diags.has_errors()) {
        let c = elab::elaborate(spec, &mut diags);
        if !diags.has_errors() {
            let g = grammar::build(&c);
            let t = grammar::lalr::build(&g);
            for d in grammar::lalr::conflict_diagnostics(&g, &t, spec.name.span) {
                diags.push(d);
            }
            if !diags.has_errors() {
                checked = Some(c);
                gram = Some((g, t));
            }
        }
    }
    diags.sort();
    CheckOutput { file, diags, checked, grammar: gram }
}

/// Generate a Python parser from a spec. On error, return the diagnostics in one-line format.
pub fn compile_python(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::python::unsupported, backend::python::generate)
}

/// Generate a Go parser from a spec. On error, return the diagnostics in one-line format.
pub fn compile_go(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::go::unsupported, backend::go::generate)
}

/// Generate a Rust parser module from a spec. On error, return the diagnostics in one-line format.
pub fn compile_rust(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::rust::unsupported, backend::rust::generate)
}

/// Generate a C parser (`<name>.h` and `<name>.c`) from a spec. On error, return the diagnostics in one-line format.
pub fn compile_c(name: &str, src: &str) -> Result<Vec<backend::OutputFile>, Vec<String>> {
    compile(name, src, backend::c::unsupported, backend::c::generate)
}

type Unsupported = fn(&elab::Checked, &grammar::Grammar) -> Vec<String>;
type Generate<T> = fn(&elab::Checked, &grammar::Grammar, &grammar::lalr::Tables) -> T;

fn compile<T>(name: &str, src: &str, unsupported: Unsupported, generate: Generate<T>) -> Result<T, Vec<String>> {
    let out = check(name, src);
    let errors: Vec<String> = out
        .diags
        .items
        .iter()
        .filter(|d| d.severity == diag::Severity::Error)
        .map(|d| diag::render_short(&out.file, d))
        .collect();
    let (Some(c), Some((g, t))) = (out.checked, out.grammar) else {
        return Err(errors);
    };
    let problems = unsupported(&c, &g);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(generate(&c, &g, &t))
}
