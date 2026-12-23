//! The polyacc command line. This file is the library module `polyacc::cli` (see `src/cli.rs`):
//! the `polyacc` binary is `polyacc::cli::main_with(vec![])`, and a binary built with other
//! backends passes them to `main_with`.

use std::process::ExitCode;
use polyacc::diag;
use polyacc::elab::{Checked, LexTarget};
use polyacc::elab::types::TypeKind;
use polyacc::elab::types::Payload;
use polyacc::span::SourceFile;

const USAGE: &str = "\
usage:
  polyacc check  <spec.polyacc>            Check a spec
  polyacc dump   <spec.polyacc>            Print a summary of the checked spec
  polyacc lex    <spec.polyacc> <input>    Tokenize a file: `polyacc run --tokens` on it (the same
                                           options), exiting with 1 after a lexical error
  polyacc run    <spec.polyacc> [<input>]  Parse input (a file, `-e <text>`, or standard input)
                                           without generating code, and print the value of the
                                           start rule as an S-expression and the errors
                 [--start <rule>]          Start rule (default: the first)
                 [-F <feature>[=<value>]]  Set a feature (repeatable); others take their first value
                 [--strict]                Stop at the first error instead of recovering
                 [--tokens]                Print the tokens instead of parsing, and exit with 1 on
                                           a lexical error: a list of
                                           {Token :kind :text :value :loc} (with --json, an array
                                           of {kind, text, value, loc} objects; no value if the
                                           token has none), laid out as values are
                 [--table]                 With --tokens: one token per line, tab-separated
                                           (location, kind, text)
                 [--trace]                 Print each step: tokens read, shifts, reductions with
                                           the values they compute, errors and recovery, the
                                           guards evaluated and the handlers' states they change
                 [--trace-items]           Also print the LR(0) items of each state entered
                 [--compact]               Print the value on one line
                 [--width <n>]             Lay the value (S-expression or JSON) out in n
                                           columns (default 100)
                 [--indent <n>]            Indent its nested parts by n spaces (default 2; 0 is
                                           the same as --compact)
                 [--json] [--no-locs]      Print the value (the AST) as JSON instead
                                           (--no-locs: without constructors' locations)
                 [--cst]                   Print the concrete syntax tree instead of the value:
                                           (rule n child ...), where n is the alternative
                                           (from 1), and tokens as \"+\" or (NUM \"12\"); with
                                           --json, {rule, alternative, children, loc} and
                                           {kind, text, loc} objects. What `list`, `option`
                                           and the like read is a list
                 [--messages <file>]       Use the syntax error messages of a .messages file
                 [-W <diagnostic>=<level>] Report a diagnostic of the `#[check]` function (its
                                           name, as in `duplicate-case`, or its code) at level
                                           none, warning or error instead (repeatable)
                 [--werror]                Report warnings as errors
                 [--init <handler>=<expr>] Start with this state of an effect handler, a Pact
                                           expression, instead of its declared one (repeatable)
  polyacc generate <spec.polyacc>          Print random valid inputs, one per line: test data, or
                                           examples of what the grammar takes. They parse, but an
                                           action may still reject one (`fail`)
                 [--start <rule>]          Start rule (default: the first)
                 [--count <n>]             How many (default: enough to use every alternative of
                                           the grammar once, which the first ones aim at anyway)
                 [--seed <n>]              Other inputs (default 1; the same seed, the same inputs)
                 [--depth <n>]             How deep rules nest in them (default 5)
                 [-F <feature>[=<value>]]  The language of that configuration
                 [--json]                  Each input as a JSON string (an input may have line
                                           breaks, if the grammar has them)
                 [-o <dir>]                Write each input to a file of its own (1.txt, 2.txt ...)
  polyacc graph  <spec.polyacc>            Print the LR automaton as a Graphviz graph (render it with
                                           `dot -Tsvg`): kernel items and reductions per state,
                                           shifts as solid edges, gotos as dashed ones, conflicts red
                 [--rules]                 Print which rules refer to which instead
                 [--lexer]                 Print the lexer DFA instead
                 [--state <n> [--depth <k>]]
                                           Only the states within k transitions of state n (k = 2)
                 [-F <feature>[=<value>]]  The table of that configuration
  polyacc test   <spec.polyacc>            Run the spec's `test` declarations with the interpreter
  polyacc states <spec.polyacc>            Print the LR(1) automaton
  polyacc list-errors <spec.polyacc>       Print a .messages template: a sentence for each state
                                           in which a syntax error can be found
  polyacc fmt    <spec.polyacc>...         Format specs in place (`-` formats standard input to
                                           standard output); unchanged files are not written
                 [--check]                 Write nothing; list the files that would change and
                                           exit with 1 if there are any
                 [--width <n>]             Line width (default 100)
  polyacc build  <spec.polyacc> --target python|go|rust|c|cpp|ocaml|ts|java [-o <dir>]
                                           Generate a parser
                 [--messages <file>]       with the syntax error messages of a .messages file
                 [--opt <key>=<value>]...  Target options; OCaml: int=int (default, 63-bit,
                                           overflow is an error) or int=int64
                 [--cython]                Python: also write _polyacc_<module>.pyx, the parser and
                                           its AST classes for Cython (cythonize -i), which the
                                           module uses when built beside it
                 [--opt <key>=<value>]     An option of an added backend (repeatable)
  polyacc ir     <spec.polyacc> [-o <file>]
                                           Write the backend IR (polyacc::ir::Ir) as an
                                           S-expression, for debugging and tools (see docs/IR.md)
                 [--json]                  As JSON instead
                 [--width <n>] [--indent <n>] [--compact]
                                           Layout, as for `run` (tables fill their lines)
                 [--messages <file>]       With the syntax error messages of a .messages file
                 [--code]                  Write the actions as the interpreter runs them, as text
                                           (for reading; the form may change)
  polyacc conformance --target <name> [--spec <spec.polyacc>]... [--keep <dir>]
                                           Check that an added backend's parsers behave like the
                                           built-in ones on the cross-language test specs (all of
                                           tests/cross/conformance.manifest by default; `interp`:
                                           the interpreter)
                 [--manifest <file>]       Another manifest
                 [--jobs <n>]              Specs run in parallel (default: the number of CPUs)
options:
  --import-root <dir>                      The directory whose files the spec may import (default:
                                           the spec's directory)
  --short                                  Print diagnostics in one-line format";

/// Run the command line with the backends of `polyacc::plugin` added to the built-in targets.
pub fn main_with(backends: Vec<Box<dyn polyacc::plugin::Backend>>) -> ExitCode {
    // Values nest as deeply as the input (`- - - 1`), and printing, comparing and dropping them
    // recurses: run on a large stack (only the part used is committed)
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `conformance` writes to the drivers it runs, and reports those that die
    if args.first().is_none_or(|a| a != "conformance") {
        die_of_broken_pipe();
    }
    let cli = move || run_with(args, &backends);
    match std::thread::Builder::new().stack_size(1 << 30).spawn(cli) {
        Ok(t) => t.join().unwrap_or(ExitCode::from(101)),
        Err(_) => ExitCode::from(101),
    }
}

/// End quietly when the reader of our output goes away (`polyacc ir x | head`), as other
/// command-line tools do. Rust ignores SIGPIPE, and `println!` then panics.
fn die_of_broken_pipe() {
    #[cfg(unix)]
    {
        extern "C" {
            fn signal(signum: i32, handler: usize) -> usize;
        }
        const SIGPIPE: i32 = 13;
        const SIG_DFL: usize = 0;
        // SAFETY: the C library's signal(), with the default action, before any other thread starts
        unsafe { signal(SIGPIPE, SIG_DFL) };
    }
}

/// Run the command line on `args` (without the program name).
pub fn run_with(all: Vec<String>, backends: &[Box<dyn polyacc::plugin::Backend>]) -> ExitCode {
    if all.first().is_some_and(|a| a == "fmt") {
        return fmt(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "conformance") {
        return polyacc::conformance::command(&all[1..], backends);
    }
    // One pass from the left: an option that takes a value takes the next argument whatever it
    // is (`-e --json` parses the text `--json`); the rest are flags and operands
    const VALUE_OPTS: &[&str] =
        &["--target", "-t", "-o", "--opt", "--messages", "--start", "-e", "--state", "--depth", "-F", "-W", "--indent", "--width", "--count", "--seed", "--init", "--import-root"];
    let mut values: Vec<(String, String)> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let mut it = all.into_iter();
    while let Some(a) = it.next() {
        if VALUE_OPTS.contains(&a.as_str()) {
            match it.next() {
                Some(v) => values.push((a, v)),
                None => {
                    polyacc::report!("error: {} needs a value\n{}", a, USAGE);
                    return ExitCode::from(2);
                }
            }
        } else {
            args.push(a);
        }
    }
    if args.first().is_some_and(|a| a == "conformance") {
        return polyacc::conformance::command(&args[1..], backends);
    }
    let mut flag = |name: &str| {
        if let Some(i) = args.iter().position(|a| a == name) {
            args.remove(i);
            true
        } else {
            false
        }
    };
    let short = flag("--short");
    let run_flags = RunFlags {
        strict: flag("--strict"),
        tokens: flag("--tokens"),
        trace: flag("--trace"),
        trace_items: flag("--trace-items"),
        lexer: flag("--lexer"),
        rules: flag("--rules"),
        cst: flag("--cst"),
        compact: flag("--compact"),
        json: flag("--json"),
        no_locs: flag("--no-locs"),
        werror: flag("--werror"),
        table: flag("--table"),
        lex: false,
    };
    let code = flag("--code");
    let cython = flag("--cython");
    // The last occurrence of an option wins; -F, -W and --opt add up, in order
    let all_of = |names: &[&str]| -> Vec<String> { values.iter().filter(|(n, _)| names.contains(&n.as_str())).map(|(_, v)| v.clone()).collect() };
    let opt = |name: &str| all_of(&[name]).pop();
    let target = all_of(&["--target", "-t"]).pop();
    let backend_opts = all_of(&["--opt"]);
    let (indent, width) = match (opt("--indent").as_deref().map(str::parse::<usize>), opt("--width").as_deref().map(str::parse::<usize>)) {
        (Some(Err(_)), _) | (_, Some(Err(_)) | Some(Ok(0))) => {
            polyacc::report!("error: --indent takes a number, and --width a positive one");
            return ExitCode::from(2);
        }
        (i, w) => (i.map_or(2, |i| i.unwrap()), w.map_or(100, |w| w.unwrap())),
    };
    let out_path = opt("-o");
    let out_dir = out_path.clone().unwrap_or_else(|| ".".into());
    let messages_path = opt("--messages");
    let start = opt("--start");
    let text = opt("-e");
    let graph_state = opt("--state");
    let graph_depth = opt("--depth");
    let features = all_of(&["-F"]);
    let levels = all_of(&["-W"]);
    let inits = all_of(&["--init"]);
    let (cmd, rest) = match args.split_first() {
        Some((c, r)) => (c.as_str(), r),
        None => {
            polyacc::report!("{}", USAGE);
            return ExitCode::from(2);
        }
    };
    let need = match cmd {
        "check" | "dump" | "states" | "build" | "list-errors" | "test" | "graph" | "ir" | "generate" => 1,
        "lex" => 2,
        "run" if (1..=2).contains(&rest.len()) => rest.len(),
        "-h" | "--help" | "help" => {
            println!("{}", USAGE);
            if !backends.is_empty() {
                println!("added targets (build -t, conformance --target):");
                for b in backends {
                    println!("  {:<40} {}", b.name(), b.description());
                }
            }
            return ExitCode::SUCCESS;
        }
        _ => {
            polyacc::report!("unknown command `{}`\n{}", cmd, USAGE);
            return ExitCode::from(2);
        }
    };
    if rest.len() != need {
        polyacc::report!("{}", USAGE);
        return ExitCode::from(2);
    }
    let path = &rest[0];
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            polyacc::report!("error: cannot read {}: {}", path, e);
            return ExitCode::from(2);
        }
    };
    let out = polyacc::check_with(path, &src, &polyacc::imports::Disk::new(path, opt("--import-root").as_deref()));
    for d in &out.diags.items {
        if matches!(cmd, "run" | "test" | "graph" | "ir" | "generate") && d.severity != diag::Severity::Error {
            continue;
        }
        if short {
            polyacc::report!("{}", diag::render_short(&out.file, d));
        } else {
            polyacc::report!("{}", diag::render(&out.file, d));
        }
    }
    let (ne, nw) = (out.diags.error_count(), out.diags.warning_count());
    let (Some(checked), Some((g, tables))) = (out.checked, out.grammar) else {
        polyacc::report!("{}: {} error(s), {} warning(s)", path, ne, nw);
        return ExitCode::from(1);
    };
    match cmd {
        "check" => {
            polyacc::report!("{}: ok ({} warning(s))", path, nw);
            ExitCode::SUCCESS
        }
        "dump" => {
            dump(&checked);
            ExitCode::SUCCESS
        }
        "ir" if code => polyacc::ir::code_command(&checked, &g, out_path.as_deref()),
        "ir" => {
            let indent = if run_flags.compact { 0 } else { indent };
            polyacc::ir::command(&checked, &g, tables, messages_path.as_deref(), run_flags.json, &polyacc::interp::Layout { width, indent, fill: true }, out_path.as_deref())
        }
        "lex" => {
            let it = polyacc::interp::Interp::new(checked, g, tables);
            let text = match std::fs::read(&rest[1]) {
                Ok(b) => String::from_utf8_lossy(&b).into_owned(),
                Err(e) => {
                    polyacc::report!("error: cannot read {}: {}", rest[1], e);
                    return ExitCode::from(2);
                }
            };
            let f = RunFlags { tokens: true, lex: true, ..run_flags };
            run(&it, &(rest[1].clone(), text), None, &features, &f, polyacc::interp::Layout { width, indent, fill: false })
        }
        "graph" => {
            let config = match polyacc::interp::config(&checked, &features) {
                Ok(c) => c,
                Err(e) => {
                    polyacc::report!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let num = |s: &Option<String>, what: &str| -> Result<Option<usize>, ExitCode> {
                match s.as_deref().map(str::parse::<usize>) {
                    None => Ok(None),
                    Some(Ok(n)) => Ok(Some(n)),
                    Some(Err(_)) => {
                        polyacc::report!("error: {} must be a number", what);
                        Err(ExitCode::from(2))
                    }
                }
            };
            let (from, depth) = match (num(&graph_state, "--state"), num(&graph_depth, "--depth")) {
                (Ok(f), Ok(d)) => (f, d.unwrap_or(2)),
                (Err(c), _) | (_, Err(c)) => return c,
            };
            if run_flags.rules {
                print!("{}", polyacc::grammar::dot::rules(&checked));
            } else if run_flags.lexer {
                let Some(l) = checked.lexers.get(checked.lexer_by_config.get(config).copied().unwrap_or(0)) else {
                    polyacc::report!("error: the specification has no token patterns, so there is no lexer");
                    return ExitCode::from(1);
                };
                if from.is_some_and(|s| s >= l.dfa.trans.len()) {
                    polyacc::report!("error: the lexer has {} states", l.dfa.trans.len());
                    return ExitCode::from(2);
                }
                let name = |s: usize| {
                    l.dfa.accept[s].map(|p| match l.targets[p] {
                        LexTarget::Token(k) => checked.tokens[k].display(),
                        LexTarget::Skip(_) => "(skip)".to_string(),
                    })
                };
                print!("{}", polyacc::grammar::dot::dfa(&l.dfa, &name, from, depth));
            } else {
                let (rg, t) = &tables.tables[tables.by_config.get(config).copied().unwrap_or(0)];
                if from.is_some_and(|s| s >= t.states.len()) {
                    polyacc::report!("error: the automaton has {} states", t.states.len());
                    return ExitCode::from(2);
                }
                if from.is_none() && t.states.len() > 300 {
                    polyacc::report!("note: {} states; `--state <n>` draws only part of the automaton", t.states.len());
                }
                print!("{}", polyacc::grammar::dot::lr(rg, t, from, depth));
            }
            ExitCode::SUCCESS
        }
        "generate" => {
            let num = |name: &str| match opt(name).as_deref().map(str::parse::<u64>) {
                None => Ok(None),
                Some(Ok(n)) => Ok(Some(n)),
                Some(Err(_)) => Err(format!("{} takes a number", name)),
            };
            let settings = (|| Ok::<_, String>((num("--count")?, num("--seed")?, num("--depth")?, polyacc::interp::config(&checked, &features)?)))();
            let (count, seed, depth, config) = match settings {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let start = start.unwrap_or_else(|| checked.rules[checked.starts[0]].name.clone());
            let mut o = polyacc::generate::Options { plain: true, seed: seed.unwrap_or(1), ..Default::default() };
            o.depth = depth.map_or(o.depth, |d| d as usize);
            generate(&checked, &g, &tables, (config, &start), count, o, run_flags.json, out_path.as_deref())
        }
        "test" => {
            let n = checked.tests.len();
            let it = polyacc::interp::Interp::new(checked, g, tables);
            let mut failed = 0;
            for k in 0..n {
                let t = &it.checked().tests[k];
                let (line, col) = out.file.line_col(t.span.lo);
                let what = format!("{}:{}:{}: test {} {:?}", path, line, col, it.checked().rules[t.rule].name, t.input);
                match it.run_test(k) {
                    Ok(()) => println!("{} ... ok", polyacc::diag::visible(&what)),
                    Err(e) => {
                        failed += 1;
                        println!("{} ... FAILED\n  {}", polyacc::diag::visible(&what), polyacc::diag::visible(&e));
                    }
                }
            }
            println!("{} passed; {} failed", n - failed, failed);
            if failed == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        "run" => {
            let mut tables = tables;
            if let Some(mp) = &messages_path {
                let msrc = match std::fs::read_to_string(mp) {
                    Ok(s) => s,
                    Err(e) => {
                        polyacc::report!("error: cannot read {}: {}", mp, e);
                        return ExitCode::from(2);
                    }
                };
                let (warnings, errors) = polyacc::apply_messages(&checked, &g, &mut tables, mp, &msrc);
                for w in warnings.iter().chain(&errors) {
                    polyacc::report!("{}", w);
                }
                if !errors.is_empty() {
                    return ExitCode::from(1);
                }
            }
            if text.is_some() && rest.len() > 1 {
                polyacc::report!("error: give the input either with -e or as a file, not both");
                return ExitCode::from(2);
            }
            let input = match (&text, rest.get(1).map(|s| s.as_str())) {
                (Some(t), _) => ("<-e>".to_string(), t.clone()),
                (None, Some(p)) if p != "-" => match std::fs::read_to_string(p) {
                    Ok(s) => (p.to_string(), s),
                    Err(e) => {
                        polyacc::report!("error: cannot read {}: {}", p, e);
                        return ExitCode::from(2);
                    }
                },
                _ => {
                    let mut s = String::new();
                    if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut s) {
                        polyacc::report!("error: cannot read standard input: {}", e);
                        return ExitCode::from(2);
                    }
                    ("<stdin>".to_string(), s)
                }
            };
            let it = polyacc::interp::Interp::new(checked, g, tables);
            for w in &levels {
                let set = match w.split_once('=') {
                    Some((d, l)) => match polyacc::interp::Level::from_name(l.trim()) {
                        Some(l) => it.set_level(d.trim(), l),
                        None => Err(format!("unknown level `{}` (the levels are none, warning and error)", l.trim())),
                    },
                    None => Err(format!("-W takes <diagnostic>=<level>, not `{}`", w)),
                };
                if let Err(e) = set {
                    polyacc::report!("error: {}", e);
                    return ExitCode::from(2);
                }
            }
            for s in &inits {
                if let Err(e) = it.init(s) {
                    polyacc::report!("error: {}", e);
                    return ExitCode::from(2);
                }
            }
            if run_flags.werror {
                it.promote_warnings();
            }
            run(&it, &input, start.as_deref(), &features, &run_flags, polyacc::interp::Layout { width, indent, fill: false })
        }
        "list-errors" => {
            let names: Vec<String> = checked.rules.iter().map(|r| r.name.clone()).collect();
            let infos: Vec<_> = tables.tables.iter().map(|(rg, t)| polyacc::backend::error_info(&checked, rg, t)).collect();
            let default = |ti: usize, s: usize| {
                let ei = &infos[ti];
                if ei.desc[s].is_empty() {
                    format!("unexpected token{}", ei.ctx[s])
                } else {
                    format!("expected {}{}", ei.desc[s], ei.ctx[s])
                }
            };
            print!("{}", polyacc::grammar::messages::list_errors(&tables, &names, &default));
            ExitCode::SUCCESS
        }
        "states" => {
            if tables.tables.len() == 1 {
                print!("{}", polyacc::grammar::lalr::describe(&tables.tables[0].0, &tables.tables[0].1));
            } else {
                for (i, (rg, t)) in tables.tables.iter().enumerate() {
                    let cfgs: Vec<String> = (0..tables.configs.len())
                        .filter(|&k| tables.by_config[k] == i)
                        .map(|k| {
                            let vs: Vec<String> =
                                tables.configs[k].iter().enumerate().map(|(f, &v)| polyacc::elab::features::assignment(&checked.features, f, v)).collect();
                            vs.join(", ")
                        })
                        .collect();
                    println!("######## table {} (configurations: {})\n", i, cfgs.join("; "));
                    print!("{}", polyacc::grammar::lalr::describe(rg, t));
                }
            }
            // Used by syntax error messages to point at an unclosed opening bracket
            let pairs: Vec<String> = polyacc::grammar::errors::bracket_pairs(&g)
                .iter()
                .map(|&(o, c)| format!("{} {}", g.terminals[o].name, g.terminals[c].name))
                .collect();
            println!("\n# bracket pairs\n  {}", if pairs.is_empty() { "(none)".to_string() } else { pairs.join(", ") });
            ExitCode::SUCCESS
        }
        "build" => {
            match target.as_deref() {
                Some(tgt @ ("python" | "py" | "go" | "rust" | "rs" | "c" | "cpp" | "c++" | "ocaml" | "ml" | "ts" | "typescript" | "java")) => {
                    type Gen = fn(&Checked, &polyacc::grammar::Grammar, &polyacc::grammar::Variants) -> Vec<polyacc::backend::OutputFile>;
                    let (problems, f): (Vec<String>, Gen) = match tgt {
                        "go" => (polyacc::backend::go::unsupported(&checked, &g), |c, g, t| vec![polyacc::backend::go::generate(c, g, t)]),
                        "rust" | "rs" => (polyacc::backend::rust::unsupported(&checked, &g), |c, g, t| vec![polyacc::backend::rust::generate(c, g, t)]),
                        "c" => (polyacc::backend::c::unsupported(&checked, &g), polyacc::backend::c::generate),
                        "cpp" | "c++" => (polyacc::backend::cpp::unsupported(&checked, &g), polyacc::backend::cpp::generate),
                        "ocaml" | "ml" => (polyacc::backend::ocaml::unsupported(&checked, &g), |c, g, t| vec![polyacc::backend::ocaml::generate(c, g, t)]),
                        "ts" | "typescript" => (polyacc::backend::ts::unsupported(&checked, &g), |c, g, t| vec![polyacc::backend::ts::generate(c, g, t)]),
                        "java" => (polyacc::backend::java::unsupported(&checked, &g), |c, g, t| vec![polyacc::backend::java::generate(c, g, t)]),
                        _ => (polyacc::backend::python::unsupported(&checked, &g), |c, g, t| vec![polyacc::backend::python::generate(c, g, t)]),
                    };
                    if !problems.is_empty() {
                        for p in problems {
                            polyacc::report!("error: {}", p);
                        }
                        return ExitCode::from(1);
                    }
                    // --opt key=value: options of the target's generator (only OCaml has some)
                    let mut ml_opts = polyacc::backend::ocaml::OcamlOptions::default();
                    let accept = |k: &str, v: &str| if matches!(tgt, "ocaml" | "ml") { ml_opts.set(k, v) } else { Err(polyacc::plugin::unknown_option(k, tgt)) };
                    if let Err(e) = polyacc::plugin::parse_opts(&backend_opts, accept) {
                        polyacc::report!("error: {}", e);
                        return ExitCode::from(2);
                    }
                    let mut tables = tables;
                    if let Some(mp) = &messages_path {
                        let msrc = match std::fs::read_to_string(mp) {
                            Ok(s) => s,
                            Err(e) => {
                                polyacc::report!("error: cannot read {}: {}", mp, e);
                                return ExitCode::from(2);
                            }
                        };
                        let (warnings, errors) = polyacc::apply_messages(&checked, &g, &mut tables, mp, &msrc);
                        for w in warnings.iter().chain(&errors) {
                            polyacc::report!("{}", w);
                        }
                        if !errors.is_empty() {
                            return ExitCode::from(1);
                        }
                    }
                    let mut files = if matches!(tgt, "ocaml" | "ml") {
                        vec![polyacc::backend::ocaml::generate_with(&checked, &g, &tables, &ml_opts)]
                    } else {
                        f(&checked, &g, &tables)
                    };
                    if cython {
                        if !matches!(tgt, "python" | "py") {
                            polyacc::report!("error: --cython is only for --target python");
                            return ExitCode::from(2);
                        }
                        files.push(polyacc::backend::python::generate_cython(&checked, &g));
                    }
                    for f in files {
                        let path = std::path::Path::new(&out_dir).join(&f.path);
                        if let Err(e) = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(&out_dir))).and_then(|_| polyacc::files::write(&path, f.contents)) {
                            polyacc::report!("error: cannot write {}: {}", path.display(), e);
                            return ExitCode::from(2);
                        }
                        if tgt == "go" {
                            // Best effort: align the output the way gofmt does (the code is valid either way)
                            let _ = std::process::Command::new("gofmt").arg("-w").arg(&path).status();
                        }
                        let states: usize = tables.tables.iter().map(|(_, t)| t.states.len()).sum();
                        let what = if tables.tables.len() == 1 { String::new() } else { format!(" in {} tables", tables.tables.len()) };
                        polyacc::report!("wrote {} ({} states{}, {} productions)", path.display(), states, what, g.prods.len());
                    }
                    ExitCode::SUCCESS
                }
                Some(name) if backends.iter().any(|b| b.name() == name) => {
                    let b = backends.iter().find(|b| b.name() == name).unwrap();
                    polyacc::plugin::build(b.as_ref(), &checked, &g, tables, messages_path.as_deref(), &backend_opts, &out_dir)
                }
                Some(other) => {
                    let mut names = vec!["python", "go", "rust", "c", "cpp", "ocaml", "ts", "java"];
                    names.extend(backends.iter().map(|b| b.name()));
                    polyacc::report!("error: unknown target `{}` (available: {})", other, names.join(", "));
                    ExitCode::from(2)
                }
                None => {
                    polyacc::report!("error: missing `--target`\n{}", USAGE);
                    ExitCode::from(2)
                }
            }
        }
        _ => unreachable!(),
    }
}

/// `polyacc generate`: the inputs go to standard output or to files in `dir`, the coverage to
/// standard error.
#[allow(clippy::too_many_arguments)]
fn generate(
    c: &Checked,
    g: &polyacc::grammar::Grammar,
    v: &polyacc::grammar::Variants,
    (config, start): (usize, &str),
    count: Option<u64>,
    opts: polyacc::generate::Options,
    json: bool,
    dir: Option<&str>,
) -> ExitCode {
    use polyacc::generate::{Generator, Unused};
    let mut gen = match Generator::new(c, v, config, start, opts) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    let out = match count {
        Some(n) => (0..n).map_while(|_| gen.sentence()).collect(),
        None => gen.cover(),
    };
    let show = |s: &str| if json { polyacc::interp::Json::Str(s.to_string()).compact() } else { s.to_string() };
    match dir {
        None => {
            for s in &out {
                println!("{}", show(&s.text));
            }
        }
        Some(dir) => {
            let write = || -> std::io::Result<()> {
                std::fs::create_dir_all(dir)?;
                for (i, s) in out.iter().enumerate() {
                    let ext = if json { "json" } else { "txt" };
                    std::fs::write(std::path::Path::new(dir).join(format!("{}.{}", i + 1, ext)), show(&s.text))?;
                }
                Ok(())
            };
            if let Err(e) = write() {
                eprintln!("error: cannot write to {}: {}", dir, e);
                return ExitCode::from(2);
            }
        }
    }
    let (used, all) = gen.coverage();
    eprintln!("{} input(s) of `{}`, using {} of its {} productions", out.len(), start, used, all);
    if count.is_none() {
        // What no input can use, by reason
        let unused = gen.unused();
        let list = |why: String, ps: Vec<usize>| {
            if ps.is_empty() {
                return;
            }
            eprintln!("not used, as {}:", why);
            for p in ps.iter().take(20) {
                eprintln!("  {}", g.show_prod(*p, None));
            }
            if ps.len() > 20 {
                eprintln!("  ... and {} more", ps.len() - 20);
            }
        };
        let of = |w: &Unused| unused.iter().filter(|(_, u)| u == w).map(|x| x.0).collect::<Vec<_>>();
        list("a conflict or a precedence always decides against them".into(), of(&Unused::Resolved));
        let mut tokens: Vec<usize> = unused.iter().filter_map(|(_, u)| if let Unused::Token(t) = u { Some(*t) } else { None }).collect();
        tokens.sort();
        tokens.dedup();
        for t in tokens {
            list(format!("the lexer never produces {}", g.terminals[t].name), of(&Unused::Token(t)));
        }
    }
    for p in gen.problems() {
        eprintln!("internal error: {}", p);
    }
    if gen.problems().next().is_none() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(101)
    }
}

/// `polyacc fmt [--check] [--width N] [--short] <files...>`; `-` is standard input. Exit code: 0,
/// 1 if `--check` finds files to change, 2 on syntax errors or unreadable files.
fn fmt(args: &[String]) -> ExitCode {
    let mut check = false;
    let mut short = false;
    let mut width = polyacc::fmt::DEFAULT_WIDTH;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--check" => check = true,
            "--short" => short = true,
            "--width" => match it.next().and_then(|w| w.parse().ok()) {
                Some(w) if w > 0 => width = w,
                _ => {
                    polyacc::report!("error: --width needs a positive number");
                    return ExitCode::from(2);
                }
            },
            "-" => files.push(a.clone()),
            f if f.starts_with('-') => {
                polyacc::report!("unknown option `{}` of `polyacc fmt`\n{}", f, USAGE);
                return ExitCode::from(2);
            }
            f => files.push(f.to_string()),
        }
    }
    if files.is_empty() {
        polyacc::report!("{}", USAGE);
        return ExitCode::from(2);
    }
    let mut failed = false;
    let mut changed = false;
    for path in &files {
        let stdin = path == "-";
        let src = if stdin {
            let mut s = String::new();
            match std::io::Read::read_to_string(&mut std::io::stdin(), &mut s) {
                Ok(_) => s,
                Err(e) => {
                    polyacc::report!("error: cannot read standard input: {}", e);
                    failed = true;
                    continue;
                }
            }
        } else {
            match std::fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    polyacc::report!("error: cannot read {}: {}", path, e);
                    failed = true;
                    continue;
                }
            }
        };
        let name = if stdin { "<stdin>" } else { path.as_str() };
        let out = match polyacc::fmt::format(&src, width) {
            Ok(out) => out,
            Err(diags) => {
                let file = SourceFile::new(name, src.as_str());
                for d in &diags.items {
                    if short {
                        polyacc::report!("{}", diag::render_short(&file, d));
                    } else {
                        polyacc::report!("{}", diag::render(&file, d));
                    }
                }
                polyacc::report!("{}: not formatted: {} error(s)", name, diags.error_count());
                failed = true;
                continue;
            }
        };
        if out == src {
            if stdin && !check {
                print!("{}", out);
            }
            continue;
        }
        changed = true;
        if check {
            println!("{}", name);
        } else if stdin {
            print!("{}", out);
        } else if let Err(e) = polyacc::files::write_named(std::path::Path::new(path), &out) {
            polyacc::report!("error: cannot write {}: {}", path, e);
            failed = true;
        }
    }
    if failed {
        ExitCode::from(2)
    } else if check && changed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn dump(c: &Checked) {
    println!("grammar {}", c.name);
    println!("\n# types");
    for t in &c.types.decls {
        if t.builtin {
            continue;
        }
        match &t.kind {
            TypeKind::Variant(cs) => {
                let kind = if t.is_enum() { "enum" } else { "variant" };
                println!("  {} ({})", t.name, kind);
                for ct in cs {
                    let p = match &ct.payload {
                        Payload::None => String::new(),
                        Payload::Tuple(ts) => format!("({})", ts.iter().map(|t| c.types.show(t)).collect::<Vec<_>>().join(", ")),
                        Payload::Record(fs) => format!(
                            " {{ {} }}",
                            fs.iter().map(|f| format!("{}: {}", f.name, c.types.show(&f.ty))).collect::<Vec<_>>().join(", ")
                        ),
                    };
                    println!("    | {}{}", ct.name, p);
                }
            }
            TypeKind::Record(fs) => {
                println!("  {} (record)", t.name);
                for f in fs {
                    println!("    {}: {}", f.name, c.types.show(&f.ty));
                }
            }
            TypeKind::Pending => {}
        }
    }
    println!("\n# tokens");
    for t in c.tokens.iter().filter(|t| t.guarded.is_none()) {
        let ty = if t.has_value { format!("({})", c.types.show(&t.ty)) } else { String::new() };
        let src = if t.pattern.is_none() { " (external)" } else if t.pattern_is_literal { " (literal)" } else { " (regex)" };
        println!("  {}{}{}", t.display(), ty, src);
    }
    let types = |ts: &[polyacc::elab::types::Ty]| ts.iter().map(|t| c.types.show(t)).collect::<Vec<_>>().join(", ");
    let effects = |es: &[usize]| format!("{{{}}}", es.iter().map(|&e| c.effects[e].name.clone()).collect::<Vec<_>>().join(", "));
    if !c.effects.is_empty() {
        println!("\n# effects");
        for e in &c.effects {
            let handler = e.handler.map_or(String::new(), |h| format!("  (handler {})", c.handlers[h].name));
            println!("  {}{}", e.name, handler);
            for o in &e.ops {
                println!("    | {}({}) -> {}", o.name, types(&o.params), c.types.show(&o.ret));
            }
        }
        println!("\n# handlers");
        for h in &c.handlers {
            println!("  {} : {}  state {}: {}", h.name, c.effects[h.effect].name, h.state, c.types.show(&h.ty));
        }
    }
    if !c.guards.is_empty() {
        println!("\n# guarded terminals");
        for x in &c.guards {
            let display = if x.display == c.tokens[x.hidden].display() { String::new() } else { format!("  \"{}\"", x.display) };
            println!("  {}{}  effects {}", c.tokens[x.hidden].display(), display, effects(&x.effects));
        }
    }
    println!("\n# rules");
    for r in &c.rules {
        let inline = if r.inline { "#[inline] " } else { "" };
        let start = if c.starts.iter().any(|&s| c.rules[s].name == r.name) { "  [start]" } else { "" };
        println!("  {}{}: {}  ({} alternative(s)){}", inline, r.name, c.types.show(&r.ty), r.alts.len(), start);
        for (i, a) in r.alts.iter().enumerate().filter(|(_, a)| !a.effects.is_empty()) {
            println!("    alternative {}: effects {}", i + 1, effects(&a.effects));
        }
    }
    if !c.lexers.is_empty() {
        println!("\n# lexer");
    }
    for (i, l) in c.lexers.iter().enumerate() {
        let used = if c.lexers.len() > 1 { format!("  (configurations {:?})", (0..c.lexer_by_config.len()).filter(|&k| c.lexer_by_config[k] == i).collect::<Vec<_>>()) } else { String::new() };
        println!("  {} DFA states, {} byte classes, {} patterns{}", l.dfa.num_states(), l.dfa.num_classes, l.targets.len(), used);
    }
}

struct RunFlags {
    strict: bool,
    tokens: bool,
    trace: bool,
    trace_items: bool,
    lexer: bool,
    rules: bool,
    cst: bool,
    compact: bool,
    json: bool,
    no_locs: bool,
    /// Warnings of the `#[check]` function are reported as errors
    werror: bool,
    /// `--tokens --table`: the tab-separated listing
    table: bool,
    /// `polyacc lex`: report lexical errors
    lex: bool,
}

/// `polyacc run`
fn run(it: &polyacc::interp::Interp, (name, text): &(String, String), start: Option<&str>, features: &[String], f: &RunFlags, layout: polyacc::interp::Layout) -> ExitCode {
    let compact = f.compact || layout.indent == 0;
    let is_lex = f.lex;
    let config = match it.config(features) {
        Ok(c) => c,
        Err(e) => {
            polyacc::report!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    let start = start.map(|s| s.to_string()).unwrap_or_else(|| it.starts()[0].to_string());
    if f.cst {
        it.keep_trees();
    }
    let show = |v: &polyacc::interp::Val| {
        if f.cst {
            if let (true, Some(j)) = (f.json, it.tree_json(text, !f.no_locs)) {
                return if compact { j.compact() } else { j.pretty_with(&layout) };
            }
            let s = it.tree_sexp(text).unwrap_or_default();
            return if compact { s } else { polyacc::interp::pretty_with(&s, &layout) };
        }
        if f.json {
            // The tree as JSON; errors are reported on stderr as without --json
            let j = it.to_json(v, !f.no_locs);
            return if compact { j.compact() } else { j.pretty_with(&layout) };
        }
        let s = it.to_sexp(v);
        if compact {
            s
        } else {
            polyacc::interp::pretty_with(&s, &layout)
        }
    };
    let report = |e: &polyacc::interp::SyntaxError| polyacc::report!("{}:{}:{}: error: {}", name, e.loc.start.line, e.loc.start.col, e.message);
    // The reports of the `#[check]` function: `file:1:2: error[PC0801]: message` (no brackets
    // without a code); only errors change the exit code
    let print_report = |r: &polyacc::interp::Report| {
        let code = it.code(r).map(|c| format!("[{}]", c)).unwrap_or_default();
        polyacc::report!("{}:{}:{}: {}{}: {}", name, r.loc.start.line, r.loc.start.col, r.level, code, r.message);
    };
    let is_error = |r: &polyacc::interp::Report| r.level == polyacc::interp::Level::Error;
    let fail = |e: String| {
        polyacc::report!("error: {}", e);
        ExitCode::from(2)
    };
    if f.json && (f.trace || f.trace_items) {
        return fail("--json cannot be used with --trace".into());
    }
    if f.cst && (f.tokens || f.trace || f.trace_items) {
        return fail("--cst cannot be used with --tokens or --trace".into());
    }
    if f.tokens {
        let toks = match it.tokenize(config, text) {
            Ok(t) => t,
            Err(e) => return fail(e),
        };
        // A lexical error (a token of kind 1, ERROR) fails the run; `polyacc lex` also reports it
        let code = if toks.iter().any(|t| t.kind == 1) { ExitCode::from(1) } else { ExitCode::SUCCESS };
        if is_lex {
            for t in toks.iter().filter(|t| t.kind == 1) {
                polyacc::report!("{}:{}: error: {}", name, t.loc.start, it.token_error(t));
            }
        }
        if f.table {
            for t in toks {
                println!("{}\t{}\t{:?}", t.loc, it.token_name(t.kind), t.text);
            }
        } else if f.json {
            // An array of {kind, text, value, loc} objects
            let j = polyacc::interp::Json::Array(toks.iter().map(|t| it.token_json(t, !f.no_locs)).collect());
            println!("{}", if compact { j.compact() } else { j.pretty_with(&layout) });
        } else {
            let s = format!("[{}]", toks.iter().map(|t| it.token_sexp(t, !f.no_locs)).collect::<Vec<_>>().join(" "));
            println!("{}", if compact { s } else { polyacc::interp::pretty_with(&s, &layout) });
        }
        return code;
    }
    if f.trace || f.trace_items {
        let mut out = String::new();
        let r = it.trace(config, &start, text, f.trace_items, &mut out);
        print!("{}", out);
        return match r {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(e) => fail(e),
        };
    }
    if f.strict {
        return match it.parse_unchecked(config, &start, text) {
            Ok(Ok(v)) => {
                // As `parse_*`, stop at the first error the check reports
                let rs = it.check(&start, &v);
                let n = rs.iter().position(is_error).map_or(rs.len(), |k| k + 1);
                for r in &rs[..n] {
                    print_report(r);
                }
                if rs[..n].iter().any(is_error) {
                    return ExitCode::from(1);
                }
                println!("{}", show(&v));
                ExitCode::SUCCESS
            }
            Ok(Err(e)) => {
                report(&e);
                ExitCode::from(1)
            }
            Err(e) => fail(e),
        };
    }
    match it.try_parse(config, &start, text) {
        Ok(r) => {
            for e in &r.errors {
                report(e);
            }
            for d in &r.diagnostics {
                print_report(d);
            }
            if let Some(v) = &r.value {
                println!("{}", show(v));
            }
            if r.accepted && r.errors.is_empty() && !r.diagnostics.iter().any(is_error) {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(e) => fail(e),
    }
}
