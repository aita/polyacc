//! The polypact command line. This file is the library module `polypact::cli` (see `src/cli.rs`):
//! the `polypact` binary is `polypact::cli::main_with(vec![])`, and a binary built with other
//! backends passes them to `main_with`.

use std::process::ExitCode;
use polypact::diag;
use polypact::elab::contexts::Step;
use polypact::elab::{Checked, LexTarget};
use polypact::elab::types::TypeKind;
use polypact::elab::types::Payload;
use polypact::span::SourceFile;

/// The standard macros panic if the reader of our output has gone away: see [`diag::write_to`]
macro_rules! print {
    ($($arg:tt)*) => { diag::write_to(std::io::stdout(), format_args!($($arg)*)) };
}

macro_rules! println {
    ($($arg:tt)*) => { diag::write_to(std::io::stdout(), format_args!("{}\n", format_args!($($arg)*))) };
}

macro_rules! eprintln {
    ($($arg:tt)*) => { diag::write_to(std::io::stderr(), format_args!("{}\n", format_args!($($arg)*))) };
}

const USAGE: &str = "\
usage:
  polypact check  <spec>                   Check a spec
                 [--werror]                Fail if there are warnings
  polypact dump   <spec>                   Print a summary of the checked spec
  polypact lex    <spec> [<input>]         Print the tokens: the same as `polypact run --tokens`
  polypact run    <spec> [<input>]         Parse input (a file, `-e <text>`, or standard input)
                                           without generating code, and print the value of the
                                           start rule as an S-expression and the errors
                 [--start <rule>]          Start rule (default: the first)
                 [-F <feature>[=<value>]]  Set a feature (repeatable); others take their default
                 [--max-errors <n>]        Stop at the n-th syntax error (default 100)
                 [--max-depth <n>]         How deep the values may be nested (default 1000)
                 [--tokens]                Print the tokens instead of parsing, and exit with 1 on
                                           a lexical error: a list of
                                           {Token :kind :text :value :loc} (with --json, an array
                                           of {kind, text, value, loc} objects; no value if the
                                           token has none), laid out as values are
                 [--table]                 With --tokens: one token per line, tab-separated
                                           (location, kind, text)
                 [--skipped]               With --tokens: also the texts of the skips with names
                 [--trace]                 Print each step: tokens read, shifts, reductions with
                                           the values they compute, errors and repairs, the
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
                 [-W <diagnostic>=<level>] Report a diagnostic of the `#[check]` function (its
                                           name, as in `duplicate-case`, or its code) at level
                                           none, warning or error instead (repeatable)
                 [--werror]                Report warnings of checks and of --lenient as errors
                 [--lenient <level>]       Parse input of another configuration of the features as
                                           that, and report at this level (none, warning, error)
                                           what is not of the chosen one. Without it these are
                                           syntax errors
                 [--locale <name>]         Print the messages of errors and reports in the language
                                           of that `locale` of the spec
                 [--init <handler>=<expr>] Start with this state of an effect handler, a Pact
                                           expression, instead of its declared one (repeatable)
                 [--glr-limit <n>]         With `#[glr]`: how many reductions the parser may make
                                           for each token, and for 1000 more, before it gives up
                                           on ambiguous input (default 200)
  polypact generate <spec>                 Print random valid inputs, one per line: test data, or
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
  polypact graph  <spec>                   Print the LR automaton as a Graphviz graph (render it with
                                           `dot -Tsvg`): kernel items and reductions per state,
                                           shifts as solid edges, gotos as dashed ones, conflicts red
                 [--rules]                 Print which rules refer to which instead
                 [--lexer]                 Print the lexer DFA instead
                 [--state <n> [--depth <k>]]
                                           Only the states within k transitions of state n (k = 2)
                 [-F <feature>[=<value>]]  The table of that configuration
  polypact test   <spec>                   Run the spec's `test` declarations with the interpreter
  polypact locale <spec> <name>            Print a `locale` declaration of the messages that the
                                           spec's locale lacks (all, if there is none yet), in
                                           English, to translate and paste
  polypact states <spec>                   Print the LR(1) automaton
  polypact fmt    <spec>...                Format specs in place (`-` formats standard input to
                                           standard output); unchanged files are not written
                 [--check]                 Write nothing; list the files that would change and
                                           exit with 1 if there are any
                 [--width <n>]             Line width (default 100)
  polypact build  <spec> --target python|go|rust|c|cpp|ocaml|ts|java [-o <file or dir>]
                                           Generate a parser (for one target; run it again for another)
                 [--opt <key>=<value>]...  Target options; OCaml: int=int (default, 63-bit,
                                           overflow is an error) or int=int64; Python:
                                           style=full (default) or style=plain
                                           Names, else they come from the grammar's: module
                                           (python, rust, ocaml, ts, c, cpp), package (go, java),
                                           class (java), namespace (cpp), prefix (c), as in
                                           package=com.example.calc
                 [--types <file>]          Make the values of the types that your code has already, as
                                           this table says (see `polypact types`)
                 [--cython]                Python: also write _polypact_<module>.pyx, the parser and
                                           its AST classes for Cython (cythonize -i), which the
                                           module uses when built beside it
                 [--opt <key>=<value>]     An option of an added backend (repeatable)
  polypact types  <spec> --target <target> --module <name> [-o <file>]
                                           Print a table that says that this module has the types of
                                           the spec, to edit and give to `polypact build --types`:
                                           names that differ (`Expr as expression`), and without
                                           the types that are to be generated
                 --update <file>           Bring a table up to date with the spec: what is gone is
                                           taken out, and types that it needs are added
  polypact ir     <spec> [-o <file>]
                                           Write the backend IR (polypact::ir::Ir) as an
                                           S-expression, for debugging and tools (see docs/IR.md)
                 [--json]                  As JSON instead
                 [--width <n>] [--indent <n>] [--compact]
                                           Layout, as for `run` (tables fill their lines)
                 [--code]                  Write the actions as the interpreter runs them, as text
                                           (for reading; the form may change)
  polypact conformance --target <name> [--spec <spec>]... [--keep <dir>]
                                           Check that an added backend's parsers behave like the
                                           built-in ones on the cross-language test specs (all of
                                           tests/cross/conformance.manifest by default; `interp`:
                                           the interpreter)
                 [--manifest <file>]       Another manifest
                 [--jobs <n>]              Specs run in parallel (default: the number of CPUs)
options:
  --import-root <dir>                      The directory whose files the spec may import (default:
                                           the spec's directory)
  --short                                  Print diagnostics in one-line format
A long option can also be written with its value as in `--max-errors=3`.
  polypact help                            Print this text; `polypact --version` the version";

const HINT: &str = "`polypact help` lists the commands and their options";

/// The options that take a value
const VALUE_OPTS: &[&str] = &[
    "--target", "-t", "-o", "--opt", "--start", "-e", "--state", "--depth", "-F", "-W", "--indent", "--width", "--count", "--seed", "--init",
    "--glr-limit", "--lenient", "--locale", "--max-errors", "--max-depth", "--import-root", "--types", "--module", "--update",
];

const FLAGS: &[&str] = &[
    "--short", "--tokens", "--trace", "--trace-items", "--lexer", "--rules", "--cst", "--compact", "--json", "--no-locs", "--werror", "--table",
    "--skipped", "--code", "--cython",
];

/// The options of a command, but for those that all take; None if there is no such command
fn options_of(cmd: &str) -> Option<&'static [&'static str]> {
    Some(match cmd {
        "check" => &["--werror"],
        "dump" | "test" | "locale" | "states" => &[],
        "run" | "lex" => &[
            "-e", "--start", "-F", "--max-errors", "--max-depth", "--tokens", "--table", "--skipped", "--trace", "--trace-items", "--compact", "--width",
            "--indent", "--json", "--no-locs", "--cst", "-W", "--werror", "--lenient", "--locale", "--init", "--glr-limit",
        ],
        "generate" => &["--start", "--count", "--seed", "--depth", "-F", "--json", "-o"],
        "graph" => &["--rules", "--lexer", "--state", "--depth", "-F"],
        "build" => &["--target", "-t", "-o", "--opt", "--cython", "--types"],
        "types" => &["--target", "-t", "-o", "--module", "--update"],
        "ir" => &["-o", "--json", "--width", "--indent", "--compact", "--code"],
        _ => return None,
    })
}

/// Run the command line with the backends of `polypact::plugin` added to the built-in targets.
pub fn main_with(backends: Vec<Box<dyn polypact::plugin::Backend>>) -> ExitCode {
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

/// End quietly when the reader of our output goes away (`polypact ir x | head`), as other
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
pub fn run_with(all: Vec<String>, backends: &[Box<dyn polypact::plugin::Backend>]) -> ExitCode {
    if all.first().is_some_and(|a| a == "fmt") {
        return fmt(&all[1..]);
    }
    if all.first().is_some_and(|a| a == "conformance") {
        return polypact::conformance::command(&all[1..], backends);
    }
    // One pass from the left: an option that takes a value takes the next argument whatever it
    // is (`-e --json` parses the text `--json`); the rest are flags and operands
    let mut values: Vec<(String, String)> = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let mut it = all.into_iter();
    while let Some(a) = it.next() {
        if let Some((n, v)) = a.split_once('=').filter(|(n, _)| n.starts_with("--") && VALUE_OPTS.contains(n)) {
            values.push((n.to_string(), v.to_string()));
        } else if VALUE_OPTS.contains(&a.as_str()) {
            match it.next() {
                Some(v) => values.push((a, v)),
                None => {
                    polypact::report!("error: `{}` needs a value ({})", a, HINT);
                    return ExitCode::from(2);
                }
            }
        } else {
            args.push(a);
        }
    }
    if args.first().is_some_and(|a| a == "conformance") {
        return polypact::conformance::command(&args[1..], backends);
    }
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) || args.first().is_some_and(|a| a == "help") {
        println!("{}", USAGE);
        if !backends.is_empty() {
            println!("added targets (build -t, conformance --target):");
            for b in backends {
                println!("  {:<40} {}", b.name(), b.description());
            }
        }
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| matches!(a.as_str(), "-V" | "--version")) {
        println!("polypact {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    // Options that polypact does not have, or this command doesn't
    let is_option = |a: &str| a.starts_with('-') && a != "-";
    let cmd = args.iter().find(|a| !is_option(a)).cloned();
    let Some(allowed) = cmd.as_deref().map(options_of) else {
        polypact::report!("{}", USAGE);
        return ExitCode::from(2);
    };
    let cmd = cmd.unwrap_or_default();
    let Some(allowed) = allowed else {
        polypact::report!("error: unknown command `{}` ({})", cmd, HINT);
        return ExitCode::from(2);
    };
    for a in args.iter().filter(|a| is_option(a)).chain(values.iter().map(|(n, _)| n)) {
        let known = FLAGS.contains(&a.as_str()) || VALUE_OPTS.contains(&a.as_str());
        if !known || !(allowed.contains(&a.as_str()) || matches!(a.as_str(), "--short" | "--import-root")) {
            let what = if known { format!("`{}` is not an option of `polypact {}`", a, cmd) } else { format!("unknown option `{}`", a) };
            polypact::report!("error: {} ({})", what, HINT);
            return ExitCode::from(2);
        }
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
    let mut run_flags = RunFlags {
        tokens: flag("--tokens"),
        trace: flag("--trace"),
        trace_items: flag("--trace-items"),
        lenient: values.iter().any(|x| x.0 == "--lenient"),
        lexer: flag("--lexer"),
        rules: flag("--rules"),
        cst: flag("--cst"),
        compact: flag("--compact"),
        json: flag("--json"),
        no_locs: flag("--no-locs"),
        werror: flag("--werror"),
        table: flag("--table"),
        skipped: flag("--skipped"),
        locale: None,
        max_errors: 0,
    };
    let code = flag("--code");
    let cython = flag("--cython");
    // -F, -W, --opt and --init add up, in order (of two -W for a diagnostic, the last one wins). Any
    // other option has one value: `build -t c -t cpp` would build only one of them
    let mut given: Vec<String> = Vec::new();
    for (name, v) in &values {
        let once = match name.as_str() {
            "-W" | "--init" => continue,
            "-F" | "--opt" => format!("{} {}", name, v.split('=').next().unwrap_or(v).trim()),
            "-t" => "--target".into(),
            _ => name.clone(),
        };
        if given.contains(&once) {
            let hint = if once == "--target" { "; run `polypact build` once for each target" } else { "" };
            polypact::report!("error: `{}` is given twice{}", once, hint);
            return ExitCode::from(2);
        }
        given.push(once);
    }
    let all_of = |names: &[&str]| -> Vec<String> { values.iter().filter(|(n, _)| names.contains(&n.as_str())).map(|(_, v)| v.clone()).collect() };
    let opt = |name: &str| all_of(&[name]).pop();
    let target = all_of(&["--target", "-t"]).pop();
    let backend_opts = all_of(&["--opt"]);
    let (indent, width) = match (opt("--indent").as_deref().map(str::parse::<usize>), opt("--width").as_deref().map(str::parse::<usize>)) {
        (Some(Err(_)), _) | (_, Some(Err(_)) | Some(Ok(0))) => {
            polypact::report!("error: --indent takes a number, and --width a positive one");
            return ExitCode::from(2);
        }
        (i, w) => (i.map_or(2, |i| i.unwrap()), w.map_or(100, |w| w.unwrap())),
    };
    let out_path = opt("-o");
    let out_dir = out_path.clone().unwrap_or_else(|| ".".into());
    let start = opt("--start");
    let text = opt("-e");
    let graph_state = opt("--state");
    let graph_depth = opt("--depth");
    let features = all_of(&["-F"]);
    let levels = all_of(&["-W"]);
    let inits = all_of(&["--init"]);
    let max_errors = match opt("--max-errors").map(|n| n.parse::<usize>()) {
        Some(Err(_) | Ok(0)) => {
            polypact::report!("error: --max-errors takes a positive number");
            return ExitCode::from(2);
        }
        n => n.map_or(0, |n| n.unwrap()),
    };
    let max_depth = match opt("--max-depth").map(|n| n.parse::<usize>()) {
        Some(Err(_) | Ok(0)) => {
            polypact::report!("error: --max-depth takes a positive number");
            return ExitCode::from(2);
        }
        n => n.map_or(0, |n| n.unwrap()),
    };
    let glr_limit = match opt("--glr-limit").map(|n| n.parse::<usize>()) {
        Some(Err(_) | Ok(0)) => {
            polypact::report!("error: --glr-limit takes a positive number");
            return ExitCode::from(2);
        }
        n => n.map(|n| n.unwrap()),
    };
    let cmd = cmd.as_str();
    let rest = &args[1..];
    let (takes, right) = match cmd {
        "run" | "lex" => ("a spec, and a file to read at most", (1..=2).contains(&rest.len())),
        "locale" => ("a spec and the name of a locale", rest.len() == 2),
        _ => ("one spec", rest.len() == 1),
    };
    if !right {
        polypact::report!("error: `polypact {}` takes {} ({})", cmd, takes, HINT);
        return ExitCode::from(2);
    }
    run_flags.tokens |= cmd == "lex";
    if let Some((_, o)) = [(run_flags.table, "--table"), (run_flags.skipped, "--skipped")].iter().find(|(on, _)| *on && !run_flags.tokens) {
        polypact::report!("error: `{}` needs `--tokens`", o);
        return ExitCode::from(2);
    }
    let path = &rest[0];
    let src = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            polypact::report!("error: cannot read {}: {}", path, e);
            return ExitCode::from(2);
        }
    };
    let out = polypact::check_with(path, &src, &polypact::imports::Disk::new(path, opt("--import-root").as_deref()));
    for d in &out.diags.items {
        if matches!(cmd, "run" | "lex" | "test" | "graph" | "ir" | "generate" | "locale") && d.severity != diag::Severity::Error {
            continue;
        }
        if short {
            polypact::report!("{}", diag::render_short(&out.file, d));
        } else {
            polypact::report!("{}", diag::render(&out.file, d));
        }
    }
    let (ne, nw) = (out.diags.error_count(), out.diags.warning_count());
    let (Some(mut checked), Some((g, tables))) = (out.checked, out.grammar) else {
        polypact::report!("{}: {} error(s), {} warning(s)", path, ne, nw);
        return ExitCode::from(1);
    };
    match cmd {
        "check" if run_flags.werror && nw > 0 => {
            polypact::report!("{}: {} warning(s), which --werror takes for errors", path, nw);
            ExitCode::from(1)
        }
        "check" => {
            polypact::report!("{}: ok ({} warning(s))", path, nw);
            ExitCode::SUCCESS
        }
        "dump" => {
            dump(&checked);
            ExitCode::SUCCESS
        }
        "ir" if code => polypact::ir::code_command(&checked, &g, out_path.as_deref()),
        "ir" => {
            let indent = if run_flags.compact { 0 } else { indent };
            polypact::ir::command(&checked, &g, tables, run_flags.json, &polypact::interp::Layout { width, indent, fill: true }, out_path.as_deref())
        }
        "graph" => {
            let config = match polypact::interp::config(&checked, &features) {
                Ok(c) => c,
                Err(e) => {
                    polypact::report!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let num = |s: &Option<String>, what: &str| -> Result<Option<usize>, ExitCode> {
                match s.as_deref().map(str::parse::<usize>) {
                    None => Ok(None),
                    Some(Ok(n)) => Ok(Some(n)),
                    Some(Err(_)) => {
                        polypact::report!("error: {} must be a number", what);
                        Err(ExitCode::from(2))
                    }
                }
            };
            let (from, depth) = match (num(&graph_state, "--state"), num(&graph_depth, "--depth")) {
                (Ok(f), Ok(d)) => (f, d.unwrap_or(2)),
                (Err(c), _) | (_, Err(c)) => return c,
            };
            if run_flags.rules {
                print!("{}", polypact::grammar::dot::rules(&checked));
            } else if run_flags.lexer {
                let Some(l) = checked.lexers.get(checked.lexer_by_config.get(config).copied().unwrap_or(0)) else {
                    polypact::report!("error: the specification has no token patterns, so there is no lexer");
                    return ExitCode::from(1);
                };
                if from.is_some_and(|s| s >= l.dfa.trans.len()) {
                    polypact::report!("error: the lexer has {} states", l.dfa.trans.len());
                    return ExitCode::from(2);
                }
                let name = |s: usize| {
                    l.dfa.accept[s].map(|p| {
                        let text = match l.targets[p] {
                            LexTarget::Token(k) => checked.tokens[k].display(),
                            LexTarget::Skip(None) => "(skip)".to_string(),
                            LexTarget::Skip(Some(k)) => format!("{} (skip)", checked.kept[k]),
                        };
                        match checked.lex[l.decls[p]].step {
                            Step::Stay => text,
                            Step::Leave => format!("{} <", text),
                            Step::Enter(c) => format!("{} > {}", text, checked.contexts[c].name),
                        }
                    })
                };
                // The names of the contexts, if there are several
                let shown = |c: usize| if checked.contexts.len() > 1 { checked.contexts[c].name.as_str() } else { "" };
                let starts: Vec<(usize, &str)> = l.starts.iter().enumerate().filter_map(|(c, s)| Some(((*s)?, shown(c)))).collect();
                print!("{}", polypact::grammar::dot::dfa(&l.dfa, &name, &starts, from, depth));
            } else {
                let (rg, t) = &tables.tables[tables.by_config.get(config).copied().unwrap_or(0)];
                if from.is_some_and(|s| s >= t.states.len()) {
                    polypact::report!("error: the automaton has {} states", t.states.len());
                    return ExitCode::from(2);
                }
                if from.is_none() && t.states.len() > 300 {
                    polypact::report!("note: {} states; `--state <n>` draws only part of the automaton", t.states.len());
                }
                print!("{}", polypact::grammar::dot::lr(rg, t, from, depth));
            }
            ExitCode::SUCCESS
        }
        "generate" => {
            let num = |name: &str| match opt(name).as_deref().map(str::parse::<u64>) {
                None => Ok(None),
                Some(Ok(n)) => Ok(Some(n)),
                Some(Err(_)) => Err(format!("{} takes a number", name)),
            };
            let settings = (|| Ok::<_, String>((num("--count")?, num("--seed")?, num("--depth")?, polypact::interp::config(&checked, &features)?)))();
            let (count, seed, depth, config) = match settings {
                Ok(x) => x,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let start = start.unwrap_or_else(|| checked.rules[checked.starts[0]].name.clone());
            let mut o = polypact::generate::Options { plain: true, seed: seed.unwrap_or(1), ..Default::default() };
            o.depth = depth.map_or(o.depth, |d| d as usize);
            generate(&checked, &g, &tables, (config, &start), count, o, run_flags.json, out_path.as_deref())
        }
        "test" => {
            let n = checked.tests.len();
            let it = polypact::interp::Interp::new(checked, g, tables);
            let mut failed = 0;
            for k in 0..n {
                let t = &it.checked().tests[k];
                let (line, col) = out.file.line_col(t.span.lo);
                let what = format!("{}:{}:{}: test {} {:?}", path, line, col, it.checked().rules[t.rule].name, t.input);
                match it.run_test(k) {
                    Ok(()) => println!("{} ... ok", polypact::diag::visible(&what)),
                    Err(e) => {
                        failed += 1;
                        println!("{} ... FAILED\n  {}", polypact::diag::visible(&what), polypact::diag::visible(&e));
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
        "run" | "lex" => {
            if text.is_some() && rest.len() > 1 {
                polypact::report!("error: give the input either with -e or as a file, not both");
                return ExitCode::from(2);
            }
            let input = match (&text, rest.get(1).map(|s| s.as_str())) {
                (Some(t), _) => ("<-e>".to_string(), t.clone()),
                (None, Some(p)) if p != "-" => match std::fs::read(p) {
                    // (As the parsers of the other targets: a wrong byte is a U+FFFD)
                    Ok(b) => (p.to_string(), String::from_utf8_lossy(&b).into_owned()),
                    Err(e) => {
                        polypact::report!("error: cannot read {}: {}", p, e);
                        return ExitCode::from(2);
                    }
                },
                _ => {
                    let mut b = Vec::new();
                    if let Err(e) = std::io::Read::read_to_end(&mut std::io::stdin(), &mut b) {
                        polypact::report!("error: cannot read standard input: {}", e);
                        return ExitCode::from(2);
                    }
                    ("<stdin>".to_string(), String::from_utf8_lossy(&b).into_owned())
                }
            };
            let it = polypact::interp::Interp::new(checked, g, tables);
            for w in &levels {
                let set = match w.split_once('=') {
                    Some((d, l)) => match polypact::interp::Level::from_name(l.trim()) {
                        Some(l) => it.set_level(d.trim(), l),
                        None => Err(format!("unknown level `{}` (the levels are none, warning and error)", l.trim())),
                    },
                    None => Err(format!("-W takes <diagnostic>=<level>, not `{}`", w)),
                };
                if let Err(e) = set {
                    polypact::report!("error: {}", e);
                    return ExitCode::from(2);
                }
            }
            if let Some(n) = glr_limit {
                it.set_glr_limit(n);
            }
            it.set_max_depth(max_depth);
            if let Some(l) = opt("--lenient") {
                let Some(level) = polypact::interp::Level::from_name(&l) else {
                    polypact::report!("error: unknown level `{}` (the levels are none, warning and error)", l);
                    return ExitCode::from(2);
                };
                let strict = run_flags.werror && level == polypact::interp::Level::Warning;
                it.set_lenient(Some(if strict { polypact::interp::Level::Error } else { level }));
            }
            for s in &inits {
                if let Err(e) = it.init(s) {
                    polypact::report!("error: {}", e);
                    return ExitCode::from(2);
                }
            }
            run_flags.max_errors = max_errors;
            run_flags.locale = opt("--locale");
            if let Some(l) = &run_flags.locale {
                let known: Vec<&str> = it.checked().locales.iter().map(|l| l.name.as_str()).collect();
                if !known.contains(&l.as_str()) {
                    let known = if known.is_empty() { "the spec has none".to_string() } else { format!("locales: {}", known.join(", ")) };
                    polypact::report!("error: unknown locale `{}` ({})", l, known);
                    return ExitCode::from(2);
                }
            }
            if run_flags.werror {
                it.promote_warnings();
            }
            run(&it, &input, start.as_deref(), &features, &run_flags, polypact::interp::Layout { width, indent, fill: false })
        }
        "locale" => {
            match polypact::elab::locale::skeleton(&checked, &g, &tables, &rest[1]) {
                Some(s) => print!("{}", s),
                None => polypact::report!("{}: locale `{}` translates every message", path, rest[1]),
            }
            ExitCode::SUCCESS
        }
        "states" => {
            if tables.tables.len() == 1 {
                print!("{}", polypact::grammar::lalr::describe(&tables.tables[0].0, &tables.tables[0].1));
            } else {
                for (i, (rg, t)) in tables.tables.iter().enumerate() {
                    let cfgs: Vec<String> = (0..tables.configs.len())
                        .filter(|&k| tables.by_config[k] == i)
                        .map(|k| {
                            let vs: Vec<String> =
                                tables.configs[k].iter().enumerate().map(|(f, &v)| polypact::elab::features::assignment(&checked.features, f, v)).collect();
                            vs.join(", ")
                        })
                        .collect();
                    println!("######## table {} (configurations: {})\n", i, cfgs.join("; "));
                    print!("{}", polypact::grammar::lalr::describe(rg, t));
                }
            }
            // Used by syntax error messages to point at an unclosed opening bracket
            let pairs: Vec<String> = polypact::grammar::errors::bracket_pairs(&g)
                .iter()
                .map(|&(o, c)| format!("{} {}", g.terminals[o].name, g.terminals[c].name))
                .collect();
            println!("\n# bracket pairs\n  {}", if pairs.is_empty() { "(none)".to_string() } else { pairs.join(", ") });
            ExitCode::SUCCESS
        }
        "types" if opt("--update").is_some() => {
            let path = opt("--update").unwrap();
            if let Some(o) = ["-o", "--module"].into_iter().find(|o| opt(o).is_some()) {
                polypact::report!("error: `--update` changes the table in place, without `{}`", o);
                return ExitCode::from(2);
            }
            let src = match std::fs::read_to_string(&path) {
                Ok(s) => s,
                Err(e) => {
                    polypact::report!("error: cannot read {}: {}", path, e);
                    return ExitCode::from(2);
                }
            };
            let Some(lang) = polypact::host::edit::target(&src) else {
                polypact::report!("error: {} is not a table of types: these start with `extern ocaml \"Module\"`", path);
                return ExitCode::from(2);
            };
            let t = target.as_deref().unwrap_or(&lang);
            let Some(lang) = polypact::host::target(t) else {
                polypact::report!("error: `polypact types` is not for --target {} yet, only for {}", t, polypact::host::TARGETS.join(", "));
                return ExitCode::from(2);
            };
            let mut diags = polypact::diag::Diagnostics::new();
            let Some(u) = polypact::host::edit::update(&src, lang, &checked.types, &mut diags) else {
                let file = SourceFile::new(&path, src.as_str());
                for d in &diags.items {
                    polypact::report!("{}", if short { diag::render_short(&file, d) } else { diag::render(&file, d) });
                }
                return ExitCode::from(1);
            };
            if u.table != src {
                if let Err(e) = polypact::files::write_named(std::path::Path::new(&path), &u.table) {
                    polypact::report!("error: cannot write {}: {}", path, e);
                    return ExitCode::from(2);
                }
            }
            u.changes.iter().for_each(|c| println!("{}", c));
            if u.changes.is_empty() {
                println!("{} is up to date", path);
            }
            if !u.generated.is_empty() {
                println!("not in the table, so generated: {}", u.generated.join(", "));
            }
            ExitCode::SUCCESS
        }
        "types" => {
            let Some(t) = target.as_deref() else {
                polypact::report!("error: `polypact types` needs --target ({})", polypact::host::TARGETS.join(", "));
                return ExitCode::from(2);
            };
            let Some(lang) = polypact::host::target(t) else {
                polypact::report!("error: `polypact types` is not for --target {} yet, only for {}", t, polypact::host::TARGETS.join(", "));
                return ExitCode::from(2);
            };
            let Some(module) = opt("--module") else {
                polypact::report!("error: `polypact types` needs --module, the module that has the types");
                return ExitCode::from(2);
            };
            if let Some(p) = out_path.as_deref().filter(|p| std::path::Path::new(p).exists()) {
                polypact::report!("error: {} exists already, and is not replaced since it may have been edited", p);
                return ExitCode::from(2);
            }
            polypact::ir::write_out(&polypact::host::template(lang, &module, &checked.types), out_path.as_deref())
        }
        "build" => {
            if let Some(t) = target.as_deref().filter(|t| opt("--types").is_some() && polypact::host::target(t).is_none()) {
                polypact::report!("error: --types is not for --target {} yet, only for {}", t, polypact::host::TARGETS.join(", "));
                return ExitCode::from(2);
            }
            match target.as_deref() {
                Some(tgt @ ("python" | "py" | "go" | "rust" | "rs" | "c" | "cpp" | "c++" | "ocaml" | "ml" | "ts" | "typescript" | "java")) => {
                    type Gen = fn(&Checked, &polypact::grammar::Grammar, &polypact::grammar::Variants) -> Vec<polypact::backend::OutputFile>;
                    let (problems, f): (Vec<String>, Gen) = match tgt {
                        "go" => (polypact::backend::go::unsupported(&checked, &g), |c, g, t| vec![polypact::backend::go::generate(c, g, t)]),
                        "rust" | "rs" => (polypact::backend::rust::unsupported(&checked, &g), |c, g, t| vec![polypact::backend::rust::generate(c, g, t)]),
                        "c" => (polypact::backend::c::unsupported(&checked, &g), polypact::backend::c::generate),
                        "cpp" | "c++" => (polypact::backend::cpp::unsupported(&checked, &g), polypact::backend::cpp::generate),
                        "ocaml" | "ml" => (polypact::backend::ocaml::unsupported(&checked, &g), |c, g, t| vec![polypact::backend::ocaml::generate(c, g, t)]),
                        "ts" | "typescript" => (polypact::backend::ts::unsupported(&checked, &g), |c, g, t| vec![polypact::backend::ts::generate(c, g, t)]),
                        "java" => (polypact::backend::java::unsupported(&checked, &g), |c, g, t| vec![polypact::backend::java::generate(c, g, t)]),
                        _ => (polypact::backend::python::unsupported(&checked, &g), |c, g, t| vec![polypact::backend::python::generate(c, g, t)]),
                    };
                    if !problems.is_empty() {
                        for p in problems {
                            polypact::report!("error: {}", p);
                        }
                        return ExitCode::from(1);
                    }
                    // --opt key=value: options of the target's generator (only OCaml and Python have some)
                    let mut ml_opts = polypact::backend::ocaml::OcamlOptions::default();
                    let mut py_opts = polypact::backend::python::PythonOptions::default();
                    let mut names = polypact::backend::output::OutputNames::default();
                    let accept = |k: &str, v: &str| {
                        names.set(tgt, k, v).unwrap_or_else(|| match tgt {
                            "ocaml" | "ml" => ml_opts.set(k, v),
                            "python" | "py" => py_opts.set(k, v),
                            _ => Err(polypact::plugin::unknown_option(k, tgt)),
                        })
                    };
                    if let Err(e) = polypact::plugin::parse_opts(&backend_opts, accept) {
                        polypact::report!("error: {}", e);
                        return ExitCode::from(2);
                    }
                    let (out_dir, file) = match polypact::backend::output::place(tgt, &out_dir) {
                        Ok(x) => x,
                        Err(e) => {
                            polypact::report!("error: {}", e);
                            return ExitCode::from(2);
                        }
                    };
                    // The name of the file is that of the module, but in Go, where it means nothing
                    if let Some(n) = file.as_ref().filter(|_| tgt != "go") {
                        let e = match &names.module {
                            Some(m) if m != n => Some(format!("-o names the file `{}`, and --opt module `{}`", n, m)),
                            _ => names.set(tgt, "module", n).expect("the target has it").err().map(|e| e.replacen("--opt module", "-o", 1)),
                        };
                        if let Some(e) = e {
                            polypact::report!("error: {}", e);
                            return ExitCode::from(2);
                        }
                    }
                    checked.output = names;
                    if let Some(path) = opt("--types") {
                        if cython || py_opts.plain {
                            polypact::report!("error: --types is not for {}", if cython { "--cython: the extension module has classes of its own" } else { "--opt style=plain" });
                            return ExitCode::from(2);
                        }
                        let src = match std::fs::read_to_string(&path) {
                            Ok(s) => s,
                            Err(e) => {
                                polypact::report!("error: cannot read {}: {}", path, e);
                                return ExitCode::from(2);
                            }
                        };
                        let lang = polypact::host::target(tgt).expect("checked above");
                        match polypact::read_types(&path, &src, lang, &checked, short) {
                            Ok(t) if lang == "ocaml" => ml_opts.types = Some(t),
                            Ok(t) => checked.output.types = Some(t),
                            Err(e) => {
                                e.iter().for_each(|e| polypact::report!("{}", e));
                                return ExitCode::from(1);
                            }
                        }
                        let problems = match lang {
                            "ocaml" => polypact::backend::ocaml::host_problems(&checked, &g, ml_opts.types.as_ref().unwrap()),
                            "ts" => polypact::backend::ts::host_problems(&checked, &g),
                            "go" => polypact::backend::go::host_problems(&checked, &g),
                            "java" => polypact::backend::java::host_problems(&checked, &g),
                            "rust" => polypact::backend::rust::host_problems(&checked, &g),
                            "cpp" => polypact::backend::cpp::host_problems(&checked, &g),
                            "c" => polypact::backend::c::host_problems(&checked, &g),
                            _ => polypact::backend::python::host_problems(&checked, &g),
                        };
                        if !problems.is_empty() {
                            problems.iter().for_each(|p| polypact::report!("error: {}: {}", path, p));
                            return ExitCode::from(1);
                        }
                    }
                    let mut files = if matches!(tgt, "ocaml" | "ml") {
                        vec![polypact::backend::ocaml::generate_with(&checked, &g, &tables, &ml_opts)]
                    } else if py_opts.plain {
                        let problems = polypact::backend::python::plain_unsupported(&checked, &g);
                        if !problems.is_empty() {
                            problems.iter().for_each(|p| polypact::report!("error: {}", p));
                            return ExitCode::from(1);
                        }
                        if cython {
                            polypact::report!("error: --cython is not for --opt style=plain");
                            return ExitCode::from(2);
                        }
                        vec![polypact::backend::python::generate_plain(&checked, &g, &tables)]
                    } else {
                        f(&checked, &g, &tables)
                    };
                    if cython {
                        if !matches!(tgt, "python" | "py") {
                            polypact::report!("error: --cython is only for --target python");
                            return ExitCode::from(2);
                        }
                        files.push(polypact::backend::python::generate_cython(&checked, &g));
                    }
                    for f in files {
                        let name = file.as_ref().filter(|_| tgt == "go").map_or(f.path, |n| format!("{}.go", n));
                        let path = std::path::Path::new(&out_dir).join(name);
                        if let Err(e) = std::fs::create_dir_all(path.parent().unwrap_or(std::path::Path::new(&out_dir))).and_then(|_| polypact::files::write(&path, f.contents)) {
                            polypact::report!("error: cannot write {}: {}", path.display(), e);
                            return ExitCode::from(2);
                        }
                        if tgt == "go" {
                            // Best effort: align the output the way gofmt does (the code is valid either way)
                            let _ = std::process::Command::new("gofmt").arg("-w").arg(&path).status();
                        }
                        let states: usize = tables.tables.iter().map(|(_, t)| t.states.len()).sum();
                        let what = if tables.tables.len() == 1 { String::new() } else { format!(" in {} tables", tables.tables.len()) };
                        polypact::report!("wrote {} ({} states{}, {} productions)", path.display(), states, what, g.prods.len());
                    }
                    ExitCode::SUCCESS
                }
                Some(name) if backends.iter().any(|b| b.name() == name) => {
                    let b = backends.iter().find(|b| b.name() == name).unwrap();
                    polypact::plugin::build(b.as_ref(), &checked, &g, tables, &backend_opts, &out_dir)
                }
                Some(other) => {
                    let mut names = vec!["python", "go", "rust", "c", "cpp", "ocaml", "ts", "java"];
                    names.extend(backends.iter().map(|b| b.name()));
                    polypact::report!("error: unknown target `{}` (available: {})", other, names.join(", "));
                    ExitCode::from(2)
                }
                None => {
                    polypact::report!("error: `polypact build` needs `--target` with one of python, go, rust, c, cpp, ocaml, ts, java");
                    ExitCode::from(2)
                }
            }
        }
        _ => unreachable!(),
    }
}

/// `polypact generate`: the inputs go to standard output or to files in `dir`, the coverage to
/// standard error.
#[allow(clippy::too_many_arguments)]
fn generate(
    c: &Checked,
    g: &polypact::grammar::Grammar,
    v: &polypact::grammar::Variants,
    (config, start): (usize, &str),
    count: Option<u64>,
    opts: polypact::generate::Options,
    json: bool,
    dir: Option<&str>,
) -> ExitCode {
    use polypact::generate::{Generator, Unused};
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
    let show = |s: &str| if json { polypact::interp::Json::Str(s.to_string()).compact() } else { s.to_string() };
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

/// `polypact fmt [--check] [--width N] [--short] <files...>`; `-` is standard input. Exit code: 0,
/// 1 if `--check` finds files to change, 2 on syntax errors or unreadable files.
fn fmt(args: &[String]) -> ExitCode {
    let mut check = false;
    let mut short = false;
    let mut width = polypact::fmt::DEFAULT_WIDTH;
    let mut given = false;
    let mut files = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--check" => check = true,
            "--short" => short = true,
            "--width" if given => {
                polypact::report!("error: `--width` is given twice");
                return ExitCode::from(2);
            }
            "--width" => match it.next().and_then(|w| w.parse().ok()) {
                Some(w) if w > 0 => (width, given) = (w, true),
                _ => {
                    polypact::report!("error: --width needs a positive number");
                    return ExitCode::from(2);
                }
            },
            "-" => files.push(a.clone()),
            f if f.starts_with('-') => {
                polypact::report!("unknown option `{}` of `polypact fmt`\n{}", f, USAGE);
                return ExitCode::from(2);
            }
            f => files.push(f.to_string()),
        }
    }
    if files.is_empty() {
        polypact::report!("{}", USAGE);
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
                    polypact::report!("error: cannot read standard input: {}", e);
                    failed = true;
                    continue;
                }
            }
        } else {
            match std::fs::read_to_string(path) {
                Ok(s) => s,
                Err(e) => {
                    polypact::report!("error: cannot read {}: {}", path, e);
                    failed = true;
                    continue;
                }
            }
        };
        let name = if stdin { "<stdin>" } else { path.as_str() };
        let out = match polypact::fmt::format(&src, width) {
            Ok(out) => out,
            Err(diags) => {
                let file = SourceFile::new(name, src.as_str());
                for d in &diags.items {
                    if short {
                        polypact::report!("{}", diag::render_short(&file, d));
                    } else {
                        polypact::report!("{}", diag::render(&file, d));
                    }
                }
                polypact::report!("{}: not formatted: {} error(s)", name, diags.error_count());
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
        } else if let Err(e) = polypact::files::write_named(std::path::Path::new(path), &out) {
            polypact::report!("error: cannot write {}: {}", path, e);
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
    if c.contexts.len() > 1 || !c.kept.is_empty() {
        println!("\n# lexical contexts");
        for (k, x) in c.contexts.iter().enumerate() {
            let shown = x.display.as_ref().map_or(String::new(), |n| format!("  \"{}\"", n));
            println!("  {}{}", x.name, shown);
            for d in c.lex.iter().filter(|d| d.context == k) {
                let what = match d.target {
                    LexTarget::Token(t) => c.tokens[t].display(),
                    LexTarget::Skip(None) => "(skip)".to_string(),
                    LexTarget::Skip(Some(s)) => format!("{} (skip)", c.kept[s]),
                };
                let step = match d.step {
                    Step::Stay => String::new(),
                    Step::Leave => " <".to_string(),
                    Step::Enter(e) => format!(" > {}", c.contexts[e].name),
                };
                println!("    {}{}", what, step);
            }
        }
    }
    let types = |ts: &[polypact::elab::types::Ty]| ts.iter().map(|t| c.types.show(t)).collect::<Vec<_>>().join(", ");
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
    tokens: bool,
    trace: bool,
    trace_items: bool,
    lenient: bool,
    lexer: bool,
    rules: bool,
    cst: bool,
    compact: bool,
    json: bool,
    no_locs: bool,
    /// Warnings of the `#[check]` function are reported as errors
    werror: bool,
    /// `--tokens --skipped`: also what the skips with names matched
    skipped: bool,
    /// `--tokens --table`: the tab-separated listing
    table: bool,
    /// The language of the messages (None: English)
    locale: Option<String>,
    max_errors: usize,
}

/// `polypact run`
fn run(it: &polypact::interp::Interp, (name, text): &(String, String), start: Option<&str>, features: &[String], f: &RunFlags, layout: polypact::interp::Layout) -> ExitCode {
    let compact = f.compact || layout.indent == 0;
    let config = match it.config(features) {
        Ok(c) => c,
        Err(e) => {
            polypact::report!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    let start = start.map(|s| s.to_string()).unwrap_or_else(|| it.starts()[0].to_string());
    if f.cst {
        it.keep_trees();
    }
    let show = |v: &polypact::interp::Val| {
        if f.cst {
            if let (true, Some(j)) = (f.json, it.tree_json(text, !f.no_locs)) {
                return if compact { j.compact() } else { j.pretty_with(&layout) };
            }
            let s = it.tree_sexp(text).unwrap_or_default();
            return if compact { s } else { polypact::interp::pretty_with(&s, &layout) };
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
            polypact::interp::pretty_with(&s, &layout)
        }
    };
    let report = |e: &polypact::interp::SyntaxError| {
        let message = f.locale.as_ref().map_or_else(|| e.message.clone(), |l| it.message_in(e, l));
        polypact::report!("{}:{}:{}: error: {}", name, e.loc.start.line, e.loc.start.col, message)
    };
    // The reports of the `#[check]` function: `file:1:2: error[PC0801]: message` (no brackets
    // without a code); only errors change the exit code
    let print_report = |r: &polypact::interp::Report| {
        let code = it.code(r).map(|c| format!("[{}]", c)).unwrap_or_default();
        let message = f.locale.as_ref().map_or_else(|| r.message.clone(), |l| it.report_in(r, l));
        polypact::report!("{}:{}:{}: {}{}: {}", name, r.loc.start.line, r.loc.start.col, r.level, code, message);
    };
    let fail = |e: String| {
        polypact::report!("error: {}", e);
        ExitCode::from(2)
    };
    if f.json && (f.trace || f.trace_items) {
        return fail("--json cannot be used with --trace".into());
    }
    if f.lenient && (f.trace || f.trace_items) {
        return fail("--lenient cannot be used with --trace".into());
    }
    if f.cst && (f.tokens || f.trace || f.trace_items) {
        return fail("--cst cannot be used with --tokens or --trace".into());
    }
    if f.tokens {
        let toks = match if f.skipped { it.tokenize_with_skipped(config, text) } else { it.tokenize(config, text) } {
            Ok(t) => t,
            Err(e) => return fail(e),
        };
        // A lexical error is a token of kind 1, ERROR
        let code = if toks.iter().any(|t| t.kind == 1) { ExitCode::from(1) } else { ExitCode::SUCCESS };
        for t in toks.iter().filter(|t| t.kind == 1) {
            polypact::report!("{}:{}: error: {}", name, t.loc.start, it.token_error(t));
        }
        if f.table {
            for t in toks {
                println!("{}\t{}\t{:?}", t.loc, it.token_name(t.kind), t.text);
            }
        } else if f.json {
            // An array of {kind, text, value, loc} objects
            let j = polypact::interp::Json::Array(toks.iter().map(|t| it.token_json(t, !f.no_locs)).collect());
            println!("{}", if compact { j.compact() } else { j.pretty_with(&layout) });
        } else {
            let s = format!("[{}]", toks.iter().map(|t| it.token_sexp(t, !f.no_locs)).collect::<Vec<_>>().join(" "));
            println!("{}", if compact { s } else { polypact::interp::pretty_with(&s, &layout) });
        }
        return code;
    }
    if f.trace || f.trace_items {
        let mut out = String::new();
        let r = it.trace_errors(config, &start, text, f.trace_items, f.max_errors, &mut out);
        print!("{}", out);
        return match r {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(e) => fail(e),
        };
    }
    match it.parse(config, &start, text, f.max_errors) {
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
            if r.ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(e) => fail(e),
    }
}
