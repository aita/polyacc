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
    /// Expanded grammar and the LALR(1) table of each configuration (Some if there were no errors)
    pub grammar: Option<(grammar::Grammar, grammar::Variants)>,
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
            if c.glr {
                for (n, p) in g.cycles() {
                    // Point at the rule, or for `list(...)` and the like at an alternative using it
                    let span = match g.nonterms[n].kind {
                        grammar::NontermKind::Rule(r) => Some(c.rules[r].span),
                        _ => {
                            // Up through the expansions using it, to a user alternative
                            let mut todo = vec![n];
                            let mut seen = vec![false; g.nonterms.len()];
                            let mut found = None;
                            while let Some(m) = todo.pop() {
                                if std::mem::replace(&mut seen[m], true) {
                                    continue;
                                }
                                for q in g.prods.iter().filter(|q| q.rhs.contains(&grammar::GSym::N(m))) {
                                    if q.span != span::Span::default() {
                                        found = Some(q.span);
                                    }
                                    todo.push(q.lhs);
                                }
                                if found.is_some() {
                                    break;
                                }
                            }
                            found
                        }
                    };
                    let Some(span) = span else { continue };
                    diags.push(
                        diag::Diagnostic::error(span, format!("`{}` can derive itself", g.nonterms[n].name))
                            .note(format!("through `{}` and symbols that can be empty", g.show_prod(p, None)))
                            .note("a GLR parser would find infinitely many readings; change the grammar so that every step reads input"),
                    );
                }
            }
            match grammar::variants(&c, &g) {
                Err(ds) => {
                    for d in ds {
                        diags.push(d);
                    }
                }
                Ok(v) => {
                    // A conflict may occur in some configurations only: report it once, saying where.
                    // Counterexamples take a search, so they are added only to conflicts that are reported.
                    let mut found: Vec<(diag::Diagnostic, Vec<bool>)> = Vec::new();
                    let mut origin: Vec<(usize, usize)> = Vec::new();
                    for (i, (rg, t)) in v.tables.iter().enumerate() {
                        for (j, d) in grammar::lalr::conflict_diagnostics(rg, t, spec.name.span, c.glr, false).into_iter().enumerate() {
                            let k = match found.iter().position(|(e, _)| *e == d) {
                                Some(k) => k,
                                None => {
                                    found.push((d, vec![false; v.configs.len()]));
                                    origin.push((i, j));
                                    found.len() - 1
                                }
                            };
                            for (cfg, &ti) in v.by_config.iter().enumerate() {
                                if ti == i {
                                    found[k].1[cfg] = true;
                                }
                            }
                        }
                    }
                    // `%expect N` silences the warnings if there are exactly N conflicts; `%glr` requires it
                    let n = found.len();
                    let silenced = c.expect.is_some_and(|(k, _)| k == n);
                    if !silenced {
                        let mut full: Vec<Option<Vec<diag::Diagnostic>>> = vec![None; v.tables.len()];
                        for (k, &(i, j)) in origin.iter().enumerate() {
                            let ds = full[i].get_or_insert_with(|| grammar::lalr::conflict_diagnostics(&v.tables[i].0, &v.tables[i].1, spec.name.span, c.glr, true));
                            found[k].0 = ds[j].clone();
                        }
                    }
                    match (c.expect, c.glr_span) {
                        (Some((k, sp)), _) if k != n => diags.push(
                            diag::Diagnostic::error(sp, format!("expected {} conflict{}, found {}", k, if k == 1 { "" } else { "s" }, n))
                                .note(format!("if that is intended, write `%expect {}`", n)),
                        ),
                        (None, Some(sp)) if n > 0 => diags.push(
                            diag::Diagnostic::error(sp, format!("the grammar has {} conflict{}", n, if n == 1 { "" } else { "s" }))
                                .note(format!("a GLR parser keeps them; declare their number with `%expect {}`", n)),
                        ),
                        _ => {}
                    }
                    for (d, member) in found {
                        if silenced && d.severity != diag::Severity::Error {
                            continue;
                        }
                        match elab::features::describe_set(&c.features, &v.configs, &member) {
                            Some(when) => diags.push(d.note(when)),
                            None => diags.push(d),
                        }
                    }
                    if !diags.has_errors() {
                        checked = Some(c);
                        gram = Some((g, v));
                    }
                }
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
type Generate<T> = fn(&elab::Checked, &grammar::Grammar, &grammar::Variants) -> T;

fn compile<T>(name: &str, src: &str, unsupported: Unsupported, generate: Generate<T>) -> Result<T, Vec<String>> {
    let out = check(name, src);
    let errors: Vec<String> = out
        .diags
        .items
        .iter()
        .filter(|d| d.severity == diag::Severity::Error)
        .map(|d| diag::render_short(&out.file, d))
        .collect();
    let (Some(c), Some((g, v))) = (out.checked, out.grammar) else {
        return Err(errors);
    };
    let problems = unsupported(&c, &g);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(generate(&c, &g, &v))
}
