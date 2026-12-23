//! polyacc: generates parsers (Python, Go, Rust, C and OCaml) from a spec of typed ADTs and a grammar.
//!
//! Pipeline: parse the spec -> semantic checks (types, actions, grammar) -> lexer DFA -> grammar expansion and LR(1) tables -> code generation.

// `polyacc::...` paths work inside the crate too (the CLI in `cli` is written with them)
extern crate self as polyacc;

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
    // The passes recurse on nested expressions (at most `parser::MAX_NESTING` levels), which
    // takes more than a thread's 2 MB in a build without optimizations: on a stack of its own
    std::thread::scope(|s| {
        let t = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, || check_here(name, src, files));
        match t.map(|t| t.join()) {
            Ok(Ok(out)) => out,
            Ok(Err(panic)) => std::panic::resume_unwind(panic),
            Err(_) => check_here(name, src, files),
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

/// Generate an OCaml parser module from a spec. On error, return the diagnostics in one-line format.
pub fn compile_ocaml(name: &str, src: &str) -> Result<backend::OutputFile, Vec<String>> {
    compile(name, src, backend::ocaml::unsupported, backend::ocaml::generate)
}

/// Generate an OCaml parser module with generator options (`int64`). On error, return the
/// diagnostics in one-line format.
pub fn compile_ocaml_with(name: &str, src: &str, opts: backend::ocaml::OcamlOptions) -> Result<backend::OutputFile, Vec<String>> {
    compile_ocaml_with_messages(name, src, None, opts).map(|(f, _)| f)
}

/// [`compile_with_messages`] for OCaml with generator options.
pub fn compile_ocaml_with_messages(
    name: &str,
    src: &str,
    messages: Option<(&str, &str)>,
    opts: backend::ocaml::OcamlOptions,
) -> Result<(backend::OutputFile, Vec<String>), Vec<String>> {
    let mut warnings = Vec::new();
    let mut set = |c: &elab::Checked, g: &grammar::Grammar, v: &mut grammar::Variants| -> Vec<String> {
        let Some((mname, msrc)) = messages else { return vec![] };
        let (problems, errors) = apply_messages(c, g, v, mname, msrc);
        warnings = problems;
        errors
    };
    compile_inner(name, src, backend::ocaml::unsupported, |c, g, v| backend::ocaml::generate_with(c, g, v, &opts), &mut set).map(|f| (f, warnings))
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

/// Generate a parser for `target` (python, go, rust, c, cpp, ocaml, ts or java), with the hand-written syntax error
/// messages of a `.messages` file given as (file name, contents). On error, return the diagnostics
/// in one-line format; warnings about the messages file are returned with the output.
pub fn compile_with_messages(target: &str, name: &str, src: &str, messages: Option<(&str, &str)>) -> Result<(Vec<backend::OutputFile>, Vec<String>), Vec<String>> {
    let mut warnings = Vec::new();
    let mut set = |c: &elab::Checked, g: &grammar::Grammar, v: &mut grammar::Variants| -> Vec<String> {
        let Some((mname, msrc)) = messages else { return vec![] };
        let (problems, errors) = apply_messages(c, g, v, mname, msrc);
        warnings = problems;
        errors
    };
    match target {
        "python" => compile_inner(name, src, backend::python::unsupported, |c, g, v| vec![backend::python::generate(c, g, v)], &mut set),
        "go" => compile_inner(name, src, backend::go::unsupported, |c, g, v| vec![backend::go::generate(c, g, v)], &mut set),
        "rust" => compile_inner(name, src, backend::rust::unsupported, |c, g, v| vec![backend::rust::generate(c, g, v)], &mut set),
        "java" => compile_inner(name, src, backend::java::unsupported, |c, g, v| vec![backend::java::generate(c, g, v)], &mut set),
        "c" => compile_inner(name, src, backend::c::unsupported, backend::c::generate, &mut set),
        "cpp" => compile_inner(name, src, backend::cpp::unsupported, backend::cpp::generate, &mut set),
        "ocaml" => return compile_ocaml_with_messages(name, src, messages, Default::default()).map(|(f, w)| (vec![f], w)),
        "ts" | "typescript" => compile_inner(name, src, backend::ts::unsupported, |c, g, v| vec![backend::ts::generate(c, g, v)], &mut set),
        _ => Err(vec![format!("unknown target `{}`", target)]),
    }
    .map(|files| (files, warnings))
}

/// Read a `.messages` file into the tables. Returns (warnings, errors), each as `file:line: text`.
pub fn apply_messages(c: &elab::Checked, g: &grammar::Grammar, v: &mut grammar::Variants, name: &str, src: &str) -> (Vec<String>, Vec<String>) {
    let (entries, mut problems) = grammar::messages::parse(src);
    let names: Vec<String> = c.rules.iter().map(|r| r.name.clone()).collect();
    problems.extend(grammar::messages::apply(g, v, &names, &entries));
    problems.sort_by_key(|p| p.1);
    let show = |p: &grammar::messages::Problem| format!("{}:{}: {}: {}", name, p.1, if p.0 { "error" } else { "warning" }, p.2);
    (problems.iter().filter(|p| !p.0).map(show).collect(), problems.iter().filter(|p| p.0).map(show).collect())
}

type Unsupported = fn(&elab::Checked, &grammar::Grammar) -> Vec<String>;
type Generate<T> = fn(&elab::Checked, &grammar::Grammar, &grammar::Variants) -> T;

fn compile<T>(name: &str, src: &str, unsupported: Unsupported, generate: Generate<T>) -> Result<T, Vec<String>> {
    compile_inner(name, src, unsupported, generate, &mut |_, _, _| vec![])
}

type SetMessages<'a> = dyn FnMut(&elab::Checked, &grammar::Grammar, &mut grammar::Variants) -> Vec<String> + 'a;

fn compile_inner<T>(name: &str, src: &str, unsupported: Unsupported, generate: impl FnOnce(&elab::Checked, &grammar::Grammar, &grammar::Variants) -> T, set: &mut SetMessages) -> Result<T, Vec<String>> {
    let out = check(name, src);
    let errors: Vec<String> = out
        .diags
        .items
        .iter()
        .filter(|d| d.severity == diag::Severity::Error)
        .map(|d| diag::render_short(&out.file, d))
        .collect();
    let (Some(c), Some((g, mut v))) = (out.checked, out.grammar) else {
        return Err(errors);
    };
    let errors = set(&c, &g, &mut v);
    if !errors.is_empty() {
        return Err(errors);
    }
    let problems = unsupported(&c, &g);
    if !problems.is_empty() {
        return Err(problems);
    }
    Ok(generate(&c, &g, &v))
}
