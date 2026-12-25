//! `polypact-pyref`: the polypact command line with one more target, `pyref`.
//!
//! The `pyref` backend is the reference external backend. It proves that the IR
//! (`polypact::ir::Ir`) holds everything a backend needs: its Python module is the IR, embedded
//! as JSON, plus a generic table-driven runtime that interprets it (lexer, LR parsing, recovery,
//! repairs, effects and guards, GLR, the typed action IR, reports). It reads nothing but the IR.
//!
//! ```text
//! cargo run --release -- build spec.polypact -t pyref -o out
//! cargo run --release -- conformance --target pyref --manifest ../../tests/cross/conformance.manifest
//! ```

use polypact::backend::OutputFile;
use polypact::ir::{Callee, Expr, ExprKind, Ir};
use polypact::plugin::{Backend, Driver, Generated, NoDriver, Options, Problem};

/// The IR version this backend reads (`polypact::ir::IR_VERSION` when it was written)
const IR_VERSION: u32 = 13;

const RUNTIME: &str = include_str!("runtime.py");
const DRIVER: &str = include_str!("driver.py");

/// The built-in functions the runtime implements (an IR from a newer polypact may use others)
const BUILTINS: &[&str] = &[
    "parse_int", "parse_float", "int_to_string", "concat", "reverse", "len", "trace", "loc_of", "at", "same_start", "chars", "char_code", "char_of", "quote", "map_empty", "map_get", "map_set", "map_remove",
    "int_to_float", "float_to_string", "parse_int_base", "parse_hex_float", "contains", "starts_with", "ends_with", "slice", "replace", "trim", "trim_start", "trim_end", "to_lower", "to_upper", "split", "join", "unescape",
];

/// The binary operators the runtime implements
const OPERATORS: &[&str] = &[
    "and", "or", "eq", "ne", "add", "sub", "mul", "div", "rem", "bit_and", "bit_or", "bit_xor", "shl", "shr", "lt", "le", "gt", "ge", "neg", "bit_not",
];

struct PyRef;

/// Names of built-ins and operators the expression uses that the runtime does not know
fn unknown(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Call(Callee::Builtin(b), _) if !BUILTINS.contains(&b.as_str()) => out.push(format!("built-in function `{}`", b)),
        ExprKind::Binary(op, _, _) | ExprKind::Unary(op, _) if !OPERATORS.contains(&op.as_str()) => out.push(format!("operator `{}`", op)),
        _ => {}
    }
    match &e.kind {
        ExprKind::Ctor { args: xs, .. } | ExprKind::Record { fields: xs, .. } | ExprKind::Tuple(xs) | ExprKind::List(xs) | ExprKind::Call(_, xs) => {
            xs.iter().for_each(|x| unknown(x, out))
        }
        ExprKind::Field { expr: a, .. } | ExprKind::Some(a) | ExprKind::Not(a) | ExprKind::Unary(_, a) => unknown(a, out),
        ExprKind::Cons(a, b) | ExprKind::Append(a, b) | ExprKind::Fail(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Let(_, a, b) => {
            unknown(a, out);
            unknown(b, out)
        }
        ExprKind::If(a, b, c) => [a, b, c].iter().for_each(|x| unknown(x, out)),
        ExprKind::Match(s, arms) => {
            unknown(s, out);
            for a in arms {
                if let Some(g) = &a.guard {
                    unknown(g, out);
                }
                unknown(&a.body, out);
            }
        }
        _ => {}
    }
}

/// A Python string literal
fn py_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The name of the module, with a `_` at the end if Python itself needs a module of that name
fn module_name(opts: &Options) -> String {
    let name = opts.get("module").unwrap_or(&opts.module);
    if polypact::backend::python::module_ok(name) { name.to_string() } else { format!("{}_", name) }
}

impl Backend for PyRef {
    fn name(&self) -> &str {
        "pyref"
    }

    fn description(&self) -> &str {
        "Python module interpreting the IR (the reference external backend)"
    }

    /// `--opt module=<name>`: the module's name (default: the spec's)
    fn check_option(&self, key: &str, value: &str) -> Result<(), String> {
        match key {
            "module" if !value.is_empty() && value.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) => Ok(()),
            "module" => Err(format!("--opt module takes a Python identifier, not `{}`", value)),
            _ => Err(polypact::plugin::unknown_option(key, self.name())),
        }
    }

    /// The runtime has effects, handlers and guarded terminals. (The default is false: polypact then
    /// refuses specs that use them.)
    fn supports_effects(&self) -> bool {
        true
    }

    fn generate(&self, ir: &Ir, opts: &Options) -> Result<Generated, Vec<Problem>> {
        if ir.version != IR_VERSION {
            return Err(vec![Problem::error(format!("IR version {} is not supported (this backend reads version {})", ir.version, IR_VERSION))]);
        }
        let mut missing = Vec::new();
        for r in &ir.rules {
            for a in &r.alts {
                unknown(&a.action, &mut missing);
            }
        }
        for f in &ir.functions {
            unknown(&f.body, &mut missing);
        }
        for h in &ir.handlers {
            unknown(&h.init, &mut missing);
            h.clauses.iter().for_each(|c| unknown(&c.body, &mut missing));
        }
        for g in &ir.guards {
            unknown(&g.expr, &mut missing);
        }
        if ir.lexers.is_empty() {
            missing.push("an external lexer (the spec has no token patterns)".to_string());
        }
        if !missing.is_empty() {
            missing.sort();
            missing.dedup();
            return Err(missing.into_iter().map(|m| Problem::error(format!("pyref does not support {}", m))).collect());
        }
        let json = polypact::ir::tree::to_tree(ir).json(&polypact::interp::Layout { indent: 0, ..Default::default() });
        let module = format!(
            "# Parser for `{}`, generated by polypact (target pyref). Do not edit.\n# The IR of the spec (polypact::ir::Ir as JSON), interpreted by the runtime below.\nIR_JSON = {}\n\n{}",
            ir.name,
            py_str(&json),
            RUNTIME
        );
        let name = module_name(opts);
        Ok(Generated { files: vec![OutputFile { path: format!("{}.py", name), contents: module }], warnings: vec![] })
    }

    fn driver(&self, ir: &Ir, opts: &Options, spec: &str) -> Result<Driver, NoDriver> {
        // The driver supplies the externs of the conformance specs; others it cannot run
        let known = ["classify", "unquote", "hex", "mk"];
        if let Some(e) = ir.externs.iter().find(|e| !known.contains(&e.name.as_str())) {
            return Err(NoDriver::Skip(format!("no implementation of extern `{}` for spec {}", e.name, spec)));
        }
        let name = module_name(opts);
        Ok(Driver {
            files: vec![OutputFile { path: "driver.py".into(), contents: DRIVER.replace("MODULE", &name) }],
            build: vec![],
            run: vec!["python3".into(), "-X".into(), "utf8".into(), "driver.py".into()],
        })
    }
}

fn main() -> std::process::ExitCode {
    polypact::cli::main_with(vec![Box::new(PyRef)])
}
