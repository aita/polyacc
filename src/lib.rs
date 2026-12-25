//! polypact generates parsers in Python, Go, Rust, C, C++, OCaml, TypeScript and Java from a spec: a
//! grammar, and the algebraic data types of the syntax tree.
//!
//! This is the documentation of the library behind the `polypact` command, for those who write a
//! backend ([`plugin`]) or work on polypact. How to write specs and use the generated parsers is in the
//! [tutorial](https://github.com/aita/polypact/blob/main/docs/tutorial.md) and the
//! [reference](https://github.com/aita/polypact/tree/main/docs/reference).
//!
//! Pipeline: parse the spec -> semantic checks (types, actions, grammar) -> lexer DFA -> grammar expansion and LR(1) tables -> code generation.

// `polypact::...` paths work inside the crate too (the CLI in `cli` is written with them)
extern crate self as polypact;

pub mod ast;
pub mod backend;
pub mod cli;
pub mod conformance;
pub mod diag;
pub mod elab;
pub mod emit;
pub mod files;
pub mod fmt;
pub mod generate;
pub mod grammar;
pub mod host;
pub mod imports;
pub mod interp;
pub mod ir;
pub mod lexer;
pub mod lexgen;
pub mod lower;
pub mod parser;
pub mod plugin;
pub mod span;

use diag::Diagnostics;
use span::SourceFile;

pub struct CheckOutput {
    pub file: SourceFile,
    pub diags: Diagnostics,
    /// Some if there were no errors
    pub checked: Option<elab::Checked>,
    /// Expanded grammar and the LR(1) table of each configuration (Some if there were no errors)
    pub grammar: Option<(grammar::Grammar, grammar::Variants)>,
}

/// Check a spec file. An `import` in it reads files relative to `name`, only in its directory and
/// those below (see [`imports::Disk`]); [`check_with`] reads them otherwise, or not at all.
pub fn check(name: &str, src: &str) -> CheckOutput {
    check_with(name, src, &imports::Disk::new(name, None))
}

/// [`check`], with the imported files from `files`.
pub fn check_with(name: &str, src: &str, files: &dyn imports::Files) -> CheckOutput {
    on_own_stack(|| check_here(name, src, files))
}

/// The passes recurse on nested expressions (at most `parser::MAX_NESTING` levels), which takes
/// more than a thread's 2 MB in a build without optimizations: on a stack of its own
pub(crate) fn on_own_stack<T: Send>(work: impl Fn() -> T + Sync) -> T {
    std::thread::scope(|s| {
        let t = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, &work);
        match t.map(|t| t.join()) {
            Ok(Ok(out)) => out,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => work(),
        }
    })
}

fn check_here(name: &str, src: &str, files: &dyn imports::Files) -> CheckOutput {
    let mut diags = Diagnostics::new();
    let (file, spec) = imports::load(name, src, files, &mut diags);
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
                    // `#[expect(N)]` silences the warnings if there are exactly N conflicts; `#[glr]` requires it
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
                                .note(format!("if that is intended, write `#[expect({})]` before `grammar`", n)),
                        ),
                        (None, Some(sp)) if n > 0 => diags.push(
                            diag::Diagnostic::error(sp, format!("the grammar has {} conflict{}", n, if n == 1 { "" } else { "s" }))
                                .note(format!("a GLR parser keeps them; declare their number with `#[expect({})]` before `grammar`", n)),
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
                    let always: Vec<bool> = c.guards.iter().map(|x| matches!(x.expr.kind, elab::texpr::TExprKind::Bool(true))).collect();
                    for h in grammar::classify::untried(&g, v.tables.iter().map(|(_, t)| t), &always) {
                        let k = g.terminals[h].guarded.unwrap().1;
                        diags.push(
                            diag::Diagnostic::warning(c.guards[k].span, "this guarded terminal is unreachable: its guard is never evaluated")
                                .note("wherever it could be read, a guard before it is always true, or a precedence prefers another reading"),
                        );
                    }
                    // The effects whose states each production may change
                    fn changes(c: &elab::Checked, u: &grammar::UserAction, out: &mut Vec<usize>) {
                        out.extend(elab::effects::changed(&c.effects, &c.handlers, &c.rules[u.rule].alts[u.alt].action));
                        for s in &u.slots {
                            if let grammar::SlotSrc::Inline(u) = s {
                                changes(c, u, out);
                            }
                        }
                    }
                    let changed: Vec<Vec<usize>> = g
                        .prods
                        .iter()
                        .map(|p| {
                            let mut out = vec![];
                            if let (grammar::ProdAction::User(u), false) = (&p.action, c.guards.is_empty()) {
                                changes(&c, u, &mut out);
                            }
                            out
                        })
                        .collect();
                    let clash = |h: usize, p: usize| c.guards[g.terminals[h].guarded.unwrap().1].effects.iter().any(|e| changed[p].contains(e));
                    for (h, p) in grammar::classify::early(&g, v.tables.iter().map(|(_, t)| t), clash) {
                        let guard = &c.guards[g.terminals[h].guarded.unwrap().1];
                        let e = guard.effects.iter().find(|e| changed[p].contains(e)).unwrap();
                        diags.push(
                            diag::Diagnostic::warning(guard.span, format!("this guard may be evaluated before a reduction that changes the state of `{}`", c.effects[*e].name))
                                .label(g.prods[p].span, "reduced after the guard")
                                .note("the token causes the reduction in one reading but not in another, so the guard, which picks the reading, comes first"),
                        );
                    }
                    elab::locale::check(&c, &g, &v, &mut diags);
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

/// Generate the Cython source of the extension module for [`compile_python`]'s output.
pub fn compile_python_cython(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::python::unsupported, |c, g, _| backend::python::generate_cython(c, g))
}

/// Generate a Go parser from a spec. On error, return the diagnostics in one-line format.
pub fn compile_go(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::go::unsupported, backend::go::generate)
}

/// Generate a Java parser (`<package>/<Class>.java`) from a spec. On error, return the diagnostics in one-line format.
pub fn compile_java(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::java::unsupported, backend::java::generate)
}

/// Generate a Rust parser module from a spec. On error, return the diagnostics in one-line format.
pub fn compile_rust(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::rust::unsupported, backend::rust::generate)
}

/// Generate a plain Python module (`--opt style=plain`). On error, return the diagnostics in one-line format.
pub fn compile_python_plain(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::python::plain_unsupported, backend::python::generate_plain)
}

/// Generate an OCaml parser module from a spec. On error, return the diagnostics in one-line format.
pub fn compile_ocaml(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::ocaml::unsupported, backend::ocaml::generate)
}

/// Generate an OCaml parser module with generator options (`int64`). On error, return the
/// diagnostics in one-line format.
pub fn compile_ocaml_with(name: &str, src: &str, opts: backend::ocaml::OcamlOptions) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::ocaml::unsupported, |c, g, v| backend::ocaml::generate_with(c, g, v, &opts))
}

/// Read a table of the types that the host's code has already ([`host`]), for a checked spec. On error, return
/// the diagnostics (`short`: in one-line format)
pub fn read_types(name: &str, src: &str, target: &str, c: &elab::Checked, short: bool) -> Result<host::HostTypes, Vec<String>> {
    let mut diags = Diagnostics::new();
    host::load(src, target, &c.types, &mut diags).ok_or_else(|| {
        let file = SourceFile::new(name, src);
        diags.items.iter().map(|d| if short { diag::render_short(&file, d) } else { diag::render(&file, d) }).collect()
    })
}

/// Generate a C parser (`<name>.h` and `<name>.c`) from a spec. On error, return the diagnostics in one-line format.
pub fn compile_c(name: &str, src: &str) -> Result<Vec<backend::OutputFile>, Vec<String>> {
    compile(name, src, backend::c::unsupported, backend::c::generate)
}

/// Generate a C++ parser (`<name>.hpp` and `<name>.cpp`) from a spec. On error, return the diagnostics in one-line format.
pub fn compile_cpp(name: &str, src: &str) -> Result<Vec<backend::OutputFile>, Vec<String>> {
    compile(name, src, backend::cpp::unsupported, backend::cpp::generate)
}

/// Generate a TypeScript parser module from a spec. On error, return the diagnostics in one-line format.
pub fn compile_ts(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::ts::unsupported, backend::ts::generate)
}

/// Generate a parser for `target` (python, go, rust, c, cpp, ocaml, ts or java). On error, return the
/// diagnostics in one-line format.
pub fn compile_target(target: &str, name: &str, src: &str) -> Result<Vec<backend::OutputFile>, Vec<String>> {
    match target {
        "python" => compile_python(name, src).map(|f| vec![f]),
        "go" => compile_go(name, src).map(|f| vec![f]),
        "rust" => compile_rust(name, src).map(|f| vec![f]),
        "java" => compile_java(name, src).map(|f| vec![f]),
        "c" => compile_c(name, src),
        "cpp" => compile_cpp(name, src),
        "ocaml" => compile_ocaml(name, src).map(|f| vec![f]),
        "ts" | "typescript" => compile_ts(name, src).map(|f| vec![f]),
        _ => Err(vec![format!("unknown target `{}`", target)]),
    }
}

type Unsupported = fn(&elab::Checked, &grammar::Grammar) -> Vec<String>;

fn compile<T>(name: &str, src: &str, unsupported: Unsupported, generate: impl FnOnce(&elab::Checked, &grammar::Grammar, &grammar::Variants) -> T) -> Result<T, Vec<String>> {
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
