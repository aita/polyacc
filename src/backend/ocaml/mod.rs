//! OCaml backend: generates a single OCaml module (`calc.ml`, module `Calc`) with the types, lexer,
//! parser tables, runtime and the public API (`parse_<start>`,
//! `start_<start>`, `tokenize`, `sexp_<type>`). Standard library only (OCaml 4.14+).
//!
//! Types map to OCaml's own: variants (with a location: `'k node = { kind; loc }`), records,
//! `int` (or `int64` with `OcamlOptions::int64`), `float`, `string`, `list`, `option` and tuples. Semantic values on the stack are
//! `Obj.t`, as in Menhir's table back end; the API is typed.
//!
//! Functions and actions are printed from the lowered code (`body`).

use super::layout::{self, Cells, LexLayout, Nums, ParseLayout, StateLayout};
use super::{camel_case, snake_case, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::{Grammar, Variants};
use crate::ir::code::{fits63, FunId, ProdAction, Type};
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use types::Cx;

mod body;
mod host;
pub mod style;
mod types;
#[cfg(test)]
pub(crate) use body::policy;

const RUNTIME: &str = include_str!("runtime.ml");
const FAST: &str = include_str!("fast.ml");
const STRINGS: &str = include_str!("strings.ml");
const INT_NATIVE: &str = include_str!("native.ml");
const INT_INT64: &str = include_str!("int64.ml");

/// Options of the OCaml generator (`polypact build -t ocaml --opt int=int64`)
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OcamlOptions {
    /// Pact's `int` is `int64` (bit-identical with the other targets) instead of OCaml's 63-bit
    /// `int`, where a result that does not fit is the action error "integer overflow"
    pub int64: bool,
    /// The types that a module of the user's has already (`--types`)
    pub types: Option<crate::host::HostTypes>,
}

impl OcamlOptions {
    /// Set an option from `--opt key=value`
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match (key, value) {
            ("int", "int") => self.int64 = false,
            ("int", "int64") => self.int64 = true,
            ("int", v) => return Err(format!("unknown value `{}` for the OCaml option `int` (int or int64)", v)),
            (k, _) => return Err(format!("unknown OCaml option `{}` (the options are: int=int|int64, module=<name>)", k)),
        }
        Ok(())
    }
}

const KEYWORDS: &[&str] = &[
    "and", "as", "assert", "asr", "begin", "class", "constraint", "do", "done", "downto", "else", "end", "exception", "external",
    "false", "for", "fun", "function", "functor", "if", "in", "include", "inherit", "initializer", "land", "lazy", "let", "lor",
    "lsl", "lsr", "lxor", "match", "method", "mod", "module", "mutable", "new", "nonrec", "object", "of", "open", "or", "private",
    "rec", "sig", "struct", "then", "to", "true", "try", "type", "val", "virtual", "when", "while", "with", "parser", "effect",
];

/// Type names generated types must not take (predefined types and the runtime's types).
const RESERVED_TYPES: &[&str] = &[
    "int", "float", "bool", "char", "string", "bytes", "unit", "exn", "array", "list", "option", "result", "int32", "int64",
    "nativeint", "format", "format4", "format6", "lazy_t", "ref", "seq", "extension_constructor", "floatarray", "pos", "loc", "node",
    "syntax_error", "diagnostic_info", "report", "parse_error", "token", "env", "stack_element", "lr_item", "handling_error", "checkpoint",
    "externs", "features", "levels", "t",
];

/// Constructor names user constructors must not take (predefined and the runtime's).
const RESERVED_CTORS: &[&str] = &[
    "Some", "None", "Ok", "Error", "true", "false", "Not_found", "Failure", "Exit", "Invalid_argument", "End_of_file",
    "Division_by_zero", "Match_failure", "Assert_failure", "Stack_overflow", "Out_of_memory", "Sys_error", "Sys_blocked_io",
    "Undefined_recursive_module", "Parse_error", "Action_error", "Ty_error", "InputNeeded", "Shifting", "AboutToReduce",
    "HandlingError", "Accepted", "Rejected", "Fast_accepted", "Fast_stopped", "Level",
];

/// Module names that would shadow the standard library's.
pub(super) const STDLIB_MODULES: &[&str] = &[
    "stdlib", "list", "array", "string", "bytes", "char", "int", "int32", "int64", "float", "option", "result", "seq", "hashtbl",
    "map", "set", "buffer", "printf", "format", "obj", "lazy", "uchar", "fun", "sys", "printexc", "bool", "unit", "lexing",
    "parsing", "queue", "stack", "scanf", "random", "filename", "gc", "weak", "ephemeron", "digest", "complex", "either", "in_channel",
    "out_channel", "camlinternal_format", "std_exit",
];

/// Constructs that cannot be represented by the OCaml backend (none so far).
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

/// Why the types of a table cannot be used
pub fn host_problems(c: &Checked, g: &Grammar, types: &crate::host::HostTypes) -> Vec<String> {
    host::problems(types, c, &crate::lower::lower(c, g, false))
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    generate_with(c, g, v, &OcamlOptions::default())
}

pub fn generate_with(c: &Checked, g: &Grammar, v: &Variants, opts: &OcamlOptions) -> OutputFile {
    let mut p = Program::new(c, g, &style::OcamlStyle);
    let hosts = opts.types.as_ref().map(|t| host::Hosts::new(t, c, &mut p.names)).unwrap_or_default();
    let x = Cx { hosts, p: &p, int64: opts.int64, policy: body::policy(opts.int64).or_flat() };
    let passes = |i: usize| matches!(p.code.actions[i], ProdAction::Pick(0)) && g.prods[i].rhs.len() == 1;
    // (GLR, and tokens read as the state has it, need each state on the way)
    let folds = !c.glr && !c.has_effects();
    let tables = layout::parse_layout_as(c, g, v, folds.then_some(&passes));
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let lex = (!c.lexers.is_empty()).then(|| layout::lex_layout(c, dialects.as_ref()));
    let mut e = Emitter { dialects, c, g, v, x: &x, out: String::new(), pool: Vec::new(), pool_ix: HashMap::new(), tables, lex, err_strings: 0 };
    for r in e.tables.errors.clone() {
        e.intern(&r.ctx);
    }
    for s in e.tables.cat_names.clone() {
        e.intern(&s);
    }
    e.err_strings = e.pool.len();
    e.emit_all();
    OutputFile { path: format!("{}.ml", c.output.module.clone().unwrap_or_else(|| module_name(&c.name))), contents: e.out }
}

/// The file name (without `.ml`) of a grammar's module: `c_pp` (module `C_pp`)
pub fn module_name(grammar: &str) -> String {
    let s = snake_case(grammar);
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if s.is_empty() || !s.chars().next().unwrap().is_ascii_alphabetic() || STDLIB_MODULES.contains(&s.as_str()) {
        format!("p_{}", s)
    } else {
        s
    }
}

// ---------------- Names ----------------

fn ident_ok(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '\'' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("x{}", s)
    } else {
        s
    }
}

fn field(name: &str) -> String {
    let f = ident_ok(&snake_case(name)).to_ascii_lowercase();
    if KEYWORDS.contains(&f.as_str()) || f.starts_with("ty_") {
        format!("{}_", f)
    } else {
        f
    }
}

/// The tag of a start rule's value in `Parse_error`: `` `Program ``
fn partial(base: &str) -> String {
    format!("`{}{}", base[..1].to_ascii_uppercase(), &base[1..])
}

/// An OCaml string literal (UTF-8 is kept as is)
fn ml_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(o, "\\{:03}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// An integer literal; without `int64` it must fit 63 bits
/// `ty_locales`: the languages, and the messages of each by the English ones
fn locales(c: &Checked) -> String {
    let mut out = String::from("let ty_locales : (string * (string, string) Hashtbl.t Lazy.t) list =\n  let table entries = lazy (Hashtbl.of_seq (List.to_seq entries)) in\n  [\n");
    for l in &c.locales {
        out.push_str(&format!("    ({},\n     table [\n", ml_str(&l.name)));
        for e in &l.entries {
            out.push_str(&format!("       ({}, {});\n", ml_str(&e.key), ml_str(&e.text)));
        }
        out.push_str("     ]);\n");
    }
    out + "  ]\n\n"
}

fn ml_int(n: i64, int64: bool) -> String {
    debug_assert!(int64 || fits63(n));
    let l = if int64 { "L" } else { "" };
    if n < 0 { format!("({}{})", n, l) } else { format!("{}{}", n, l) }
}

fn ml_float(f: f64) -> String {
    if f.is_nan() {
        return "Float.nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Float.infinity".into() } else { "Float.neg_infinity".into() };
    }
    let s = format!("{:?}", f);
    let s = if s.contains('.') || s.contains('e') { s } else { format!("{}.0", s) };
    if f < 0.0 || (f == 0.0 && f.is_sign_negative()) {
        format!("({})", s)
    } else {
        s
    }
}

/// Text for a comment
fn comment(s: &str) -> String {
    s.replace("*)", "* )").replace("(*", "( *")
}

/// Integers packed in a string literal for `ty_unpack`: zigzag, then 5 bits per character, low
/// first; '#'..'B' ends a number, ']'..'|' continues it. Broken into lines of about 100 characters.
fn pack(xs: impl IntoIterator<Item = i64>) -> String {
    let mut s = String::new();
    for x in xs {
        let mut v: u64 = if x >= 0 { (x as u64) << 1 } else { ((-(x + 1)) as u64) * 2 + 1 };
        loop {
            let g = (v & 31) as u8;
            v >>= 5;
            if v == 0 {
                s.push((0x23 + g) as char);
                break;
            }
            s.push((0x5d + g) as char);
        }
    }
    let mut out = String::from("\"");
    let bytes = s.as_bytes();
    for (i, chunk) in bytes.chunks(100).enumerate() {
        if i > 0 {
            out.push_str("\\\n    ");
        }
        out.push_str(std::str::from_utf8(chunk).unwrap());
    }
    out.push('"');
    out
}

/// What is added to the numbers up to `max` of a table, to make common bytes printable: the literals
/// are shorter
fn offset(bits: u32, max: u64) -> u64 {
    match bits {
        8 if max <= 0xFF - 0x20 => 0x20,
        16 if max <= 0xFFFF - 0x2020 => 0x2020,
        _ => 0,
    }
}

/// The same for the codes of actions or gotos, which can be negative
fn code_offset(bits: u32, codes: &[i64]) -> i64 {
    if bits == 16 && codes.iter().all(|x| (-0x4040..=0xFFFF - 0x4040).contains(x)) { 0x4040 } else { 1 << (bits - 1) }
}

/// The expression that reads number `i` of `s`. `ty_at*` does not check `i`.
fn read(bits: u32, checked: bool, i: &str, offset: i64) -> String {
    format!("ty_{}{} s {} - {:#x}", if checked { "get" } else { "at" }, bits, i, offset)
}

fn nums_literal(n: &Nums, offset: u64) -> String {
    bytes_literal(&Nums { bits: n.bits, values: n.values.iter().map(|x| x + offset).collect() }.bytes())
}

/// Bytes as a string literal, broken into lines of about 100 characters
fn bytes_literal(bytes: &[u8]) -> String {
    let mut out = String::from("\"");
    let mut width = 0;
    for &b in bytes {
        if width >= 100 {
            out.push_str("\\\n    ");
            width = 0;
        }
        let start = out.len();
        match b {
            b'"' | b'\\' => out.extend(['\\', b as char]),
            // (A space at the start of a line would be skipped)
            b' ' if width == 0 => out.push_str("\\032"),
            b' '..=b'~' => out.push(b as char),
            _ => out.push_str(&format!("\\{:03}", b)),
        }
        width += out.len() - start;
    }
    out.push('"');
    out
}

/// The value `n` (> 0) symbols from the top, where `s` is what is below the top; or that of the top, `v`
fn nth(s: &str, n: usize) -> String {
    if n == 0 { "v".into() } else { format!("{}{}.ty_v", s, ".ty_b".repeat(n - 1)) }
}

/// A list under construction with one more element. It is an OCaml list in reverse order
fn push(list: &str, elem: &str) -> String {
    format!("Obj.repr ({} :: (Obj.obj {} : Obj.t list))", elem, list)
}

// ---------------- Whole file ----------------

struct Emitter<'a> {
    /// If a parser tries other configurations after a syntax error
    dialects: Option<crate::grammar::dialects::Dialects>,
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    x: &'a Cx<'a>,
    out: String,
    /// The strings of the tables, each once
    pool: Vec<String>,
    pool_ix: HashMap<String, usize>,
    tables: ParseLayout,
    lex: Option<LexLayout>,
    /// The strings of `errors` are among the first ones of the pool, this many. (It grows afterwards.)
    err_strings: usize,
}

/// The cells of the action or the goto table: the codes have the most frequent reduction of the state as
/// the production after the last
struct CellTable {
    name: &'static str,
    bits: u32,
    columns: Vec<u64>,
    column_offset: u64,
    codes: Vec<i64>,
    code_offset: i64,
}

impl CellTable {
    fn new(name: &'static str, c: &Cells, width: usize, default: i64) -> CellTable {
        let mask = (1u64 << c.bits) - 1;
        let codes = c.codes(default);
        CellTable {
            name,
            bits: c.bits,
            columns: c.cells.iter().map(|x| x & mask).collect(),
            column_offset: offset(c.bits, width as u64),
            code_offset: code_offset(c.bits, &codes),
            codes,
        }
    }

    /// (The column of a free cell, all bits set, wraps around; it is read as -1.)
    fn literal(&self) -> String {
        let fields = self.columns.iter().zip(&self.codes).flat_map(|(c, x)| [c + self.column_offset, (x + self.code_offset) as u64]);
        bytes_literal(&Nums { bits: self.bits, values: fields.collect() }.bytes())
    }

    fn readers(&self) -> String {
        let col = read(self.bits, false, "(2 * i)", self.column_offset as i64);
        let code = read(self.bits, false, "((2 * i) + 1)", self.code_offset);
        format!("let[@inline] ty_{0}_col (s : string) (i : int) : int = {1}\nlet[@inline] ty_{0}_code (s : string) (i : int) : int = {2}\n", self.name, col, code)
    }
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    fn intern(&mut self, s: &str) -> i64 {
        if let Some(&i) = self.pool_ix.get(s) {
            return i as i64;
        }
        self.pool.push(s.to_string());
        self.pool_ix.insert(s.to_string(), self.pool.len() - 1);
        (self.pool.len() - 1) as i64
    }

    /// `ty_strs ty_pool "..."`: an array of strings of the pool
    fn strs(&mut self, xs: &[String]) -> String {
        let ix: Vec<i64> = xs.iter().map(|x| self.intern(x)).collect();
        format!("ty_strs ty_pool {}", pack(ix))
    }

    fn emit_all(&mut self) {
        let c = self.c;
        self.line(crate::emit::block_header(&c.name, "(*", "*)"));
        self.line("[@@@ocaml.warning \"-4-9-23-26-27-30-32..39-40-41-42-44-45-69-70\"]");
        self.line("");
        let runtime = super::runtime_for(RUNTIME, c, self.dialects.is_some()).replace("(*@@LOCALES@@*)\n", &locales(c));
        let (base, engine) = runtime.split_once("(*@@ENGINE@@*)").unwrap();
        let numbers = self.number_functions();
        // What the functions on strings need of an int type is in its part of the runtime
        let (int, positions) = if self.x.int64 { INT_INT64 } else { INT_NATIVE }.split_once("\n(*@@STRINGS@@*)\n").unwrap();
        let strings = if self.x.p.code.uses_strings() { format!("\n{}\n{}", STRINGS, positions) } else { String::new() };
        self.out.push_str(&base.replace("(*@@INT@@*)\n", &format!("{}{}", int, strings)).replace("(*@@NUMBERS@@*)\n", &numbers));
        self.line("");
        self.token_kinds();
        self.types();
        self.out.push_str(&self.x.hosts.conversions());
        self.externs();
        self.states();
        self.out.push_str(engine);
        self.line("");
        self.features();
        self.levels();
        // The tables refer to the string pool, which is emitted before them once complete
        let body_start = self.out.len();
        self.actions_and_tables();
        self.lexer();
        let body = self.out.split_off(body_start);
        let pool: Vec<String> = self.pool.iter().map(|s| ml_str(s)).collect();
        self.line("let ty_pool : string array = [|");
        for p in pool {
            self.line(format!("  {};", p));
        }
        self.line("|]");
        self.line("");
        self.out.push_str(&body);
        self.sexp();
        self.api();
    }

    fn token_kinds(&mut self) {
        self.line("(* Token kinds ([token.kind]) *)");
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = super::kind_name(self.g, self.c, i).replace("*)", "* )");
            self.line(format!("let {} = {} (* {} *)", name, i, disp));
        }
        self.line("");
    }

    fn externs(&mut self) {
        let c = self.c;
        if c.externs.is_empty() {
            self.line("(** The grammar declares no extern functions. *)");
            self.line("type externs = unit");
            self.line("");
            return;
        }
        self.line("(** The extern functions declared in the grammar. Raising [Action_error message] reports an");
        self.line("    error at the rule being reduced (or the token being converted). *)");
        self.line("type externs = {");
        let x = self.x;
        for (f, name) in x.p.code.externs.iter().zip(&x.p.names.externs) {
            let ps: Vec<String> = if f.params.is_empty() { vec!["unit".into()] } else { f.params.iter().map(|t| x.ml_atom(*t)).collect() };
            self.line(format!("  {} : {} -> {};", name, ps.join(" -> "), x.ml_atom(f.ret)));
        }
        self.line("}");
        self.line("");
    }

    /// The type of the handlers' states. The runtime calls it `ty_states`
    fn states(&mut self) {
        if !self.c.has_effects() {
            return;
        }
        let x = self.x;
        let names = &x.p.names;
        if names.states.is_empty() {
            self.line("type ty_states = unit");
            self.line("");
            return;
        }
        self.line("(** The states of the handlers. [initial_states] gives those of the spec. *)");
        self.line(format!("type {} = {{", names.states));
        for (h, f) in x.p.code.handlers.iter().zip(&names.state) {
            self.line(format!("  {} : {};  (** The state of handler [{}] *)", f, x.ml(h.state), h.name));
        }
        self.line("}");
        self.line("");
        self.line(format!("type ty_states = {}", names.states));
        self.line("");
    }

    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        let code = &self.x.p.code;
        code.handlers.iter().any(|h| code.fun(h.init).flags.fails.holds(self.x.policy.int))
    }

    fn initial_states(&mut self) {
        let x = self.x;
        let names = &x.p.names;
        if names.states.is_empty() {
            return;
        }
        let xp = if self.c.externs.is_empty() { "" } else { " ~(externs : externs)" };
        // One after the other: OCaml does not say in which order it evaluates the fields of a record
        let lets: Vec<String> = x
            .p
            .code
            .handlers
            .iter()
            .enumerate()
            .map(|(k, h)| format!("  let s{} = {} in", k, body::call(x, h.init, &[], || "no_loc".into(), "externs")))
            .collect();
        let record: Vec<String> = names.state.iter().enumerate().map(|(k, f)| format!("{} = s{}", f, k)).collect();
        if self.init_fails() {
            self.line("(** The states of the handlers at the start, or the error that one of them raises. *)");
            self.line(format!("let initial_states{} () : ({}, syntax_error) result =", xp, names.states));
            self.line("  try");
            self.line(lets.iter().map(|l| format!("  {}", l)).collect::<Vec<_>>().join("\n"));
            self.line(format!("    Ok {{ {} }}", record.join("; ")));
            self.line("  with Ty_error (m, l) -> Error (ty_error_of m l)");
        } else {
            self.line("(** The states of the handlers at the start. *)");
            self.line(format!("let initial_states{} () : {} =", xp, names.states));
            self.line(lets.join("\n"));
            self.line(format!("  {{ {} }}", record.join("; ")));
        }
        self.line("");
        for (h, f) in x.p.code.handlers.iter().zip(&names.state) {
            self.line(format!("(** The canonical S-expression of the state of handler [{}]. *)", h.name));
            self.line(format!("let to_sexp_state_{} (v : {}) : string = {}", f, x.ml(h.state), self.top_sexp(h.state)));
            self.line("");
        }
    }

    /// The S-expression of `v`, an option as its value
    fn top_sexp(&self, ty: crate::ir::code::TyId) -> String {
        match self.x.types().get(ty) {
            Type::Option(t) => format!("ty_sexp (ty_sexp_option_top {}) v", self.x.sexp_fn(*t)),
            _ => format!("ty_sexp {} v", self.x.sexp_fn(ty)),
        }
    }

    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        let names = &self.x.p.names.feature;
        for (f, n) in c.features.iter().zip(names) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("(** Values of feature [{}], the default first. *)", f.name));
            self.line(format!("type {} = [ {} ]", n.ty, n.values.join(" | ")));
            self.line("");
        }
        self.line("(** Which grammar the parser accepts: the spec's [feature] declarations. *)");
        self.line("type features = {");
        for (f, n) in c.features.iter().zip(names) {
            self.line(format!("  {} : {};", n.field, if f.is_bool() { "bool" } else { &n.ty }));
        }
        self.line("}");
        self.line("");
        let defaults: Vec<String> = c
            .features
            .iter()
            .zip(names)
            .map(|(f, n)| format!("{} = {}", n.field, if f.is_bool() { "false" } else { &n.values[0] }))
            .collect();
        self.line("(** Every feature off or at its first value. *)");
        self.line(format!("let default_features : features = {{ {} }}", defaults.join("; ")));
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = c
            .features
            .iter()
            .zip(names)
            .zip(&strides)
            .map(|((f, n), s)| {
                let fv = format!("f.{}", n.field);
                let idx = if f.is_bool() {
                    format!("(if {} then 1 else 0)", fv)
                } else {
                    let arms: Vec<String> = n.values.iter().enumerate().map(|(i, v)| format!("{} -> {}", v, i)).collect();
                    format!("(match {} with {})", fv, arms.join(" | "))
                };
                format!("{} * {}", idx, s)
            })
            .collect();
        self.line(format!("let ty_config (f : features) : int = {}", terms.join(" + ")));
        self.line("");
    }

    /// `diagnostics`, the table of the spec's `diagnostic` declarations, `diagnostic_index` and
    /// `diagnostic_info`, and `levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let x = self.x;
        let dt = dt.0 as usize;
        let dn = x.name(dt);
        let fields = &x.p.names.level_fields;
        self.line("(** The spec's [diagnostic] declarations, in order: code (\"\" if none) and name. *)");
        self.line("let diagnostics : diagnostic_info array = [|");
        for d in &c.diagnostics {
            self.line(format!("  {{ code = {}; name = {} }};", ml_str(d.code.as_deref().unwrap_or("")), ml_str(&d.kebab())));
        }
        self.line("|]");
        self.line("");
        self.line("(** A diagnostic's index in [diagnostics]. *)");
        self.line(format!("let diagnostic_index (d : {}) : int =", dn));
        self.line("  match d.kind with");
        for (i, d) in c.diagnostics.iter().enumerate() {
            let pat = if x.types().ctors(dt)[d.ctor].fields.is_empty() { "" } else { " _" };
            self.line(format!("  | {}{} -> {}", x.ctor(dt, d.ctor), pat, i));
        }
        self.line("");
        self.line("(** A diagnostic's entry in [diagnostics]. *)");
        self.line(format!("let diagnostic_info (d : {}) : diagnostic_info = diagnostics.(diagnostic_index d)", dn));
        self.line("");
        self.line("(** The level each diagnostic is reported at; [None] keeps the level the check function");
        self.line("    reports it at, and [Some Level.None] drops it. *)");
        self.line("type levels = {");
        for f in fields {
            self.line(format!("  {} : Level.t option;", f));
        }
        self.line("}");
        self.line("");
        let unset: Vec<String> = fields.iter().map(|f| format!("{} = None", f)).collect();
        self.line("(** Every diagnostic at the level the check gives. *)");
        self.line(format!("let default_levels : levels = {{ {} }}", unset.join("; ")));
        self.line("");
        self.line("(** The level of the diagnostic with this index in [diagnostics], if it is set. *)");
        self.line("let levels_get (l : levels) (index : int) : Level.t option =");
        self.line("  match index with");
        for (i, f) in fields.iter().enumerate() {
            self.line(format!("  | {} -> l.{}", i, f));
        }
        self.line("  | _ -> None");
        self.line("");
        self.line("(** [l] with the level of the diagnostic with this name or code ([duplicate-case],");
        self.line("    [PC0703]) set; [None] if there is none. *)");
        self.line("let levels_set (name_or_code : string) (level : Level.t) (l : levels) : levels option =");
        self.line("  match name_or_code with");
        for (d, f) in c.diagnostics.iter().zip(fields) {
            let mut pats = vec![ml_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| ml_str(x)));
            self.line(format!("  | {} -> Some {{ l with {} = Some level }}", pats.join(" | "), f));
        }
        self.line("  | _ -> None");
        self.line("");
    }

    /// The calls of the externs in actions and conversions, `ty_x_<name>`: what they raise is an error
    /// at the location
    fn extern_calls(&mut self) {
        let x = self.x;
        for (f, name) in x.p.code.externs.iter().zip(&x.p.names.externs) {
            let vars: Vec<String> = (0..f.params.len()).map(|k| format!("a{}", k)).collect();
            let params: String = f.params.iter().zip(&vars).map(|(t, v)| format!(" ({} : {})", v, x.ml(*t))).collect();
            let (params, args) = if vars.is_empty() { (" ()".to_string(), "()".to_string()) } else { (params, vars.join(" ")) };
            self.line(format!("let ty_x_{} (x : externs) (loc : loc){} : {} =", name, params, x.ml(f.ret)));
            self.line(format!("  try x.{} {} with Action_error m -> raise (Ty_error (ty_text m, loc))", name, args));
            self.line("");
        }
    }

    /// The reports of the check function `f` on `v`, with `levels` and `externs` in scope
    fn run_check(&self, f: usize, v: &str) -> String {
        let level_of = if self.c.diagnostic_type.is_some() { "(fun d -> levels_get levels (diagnostic_index d))" } else { "(fun () -> None)" };
        let call = body::call(self.x, FunId(f as u32), &[v.to_string()], || "no_loc".into(), "externs");
        format!("ty_run_check {} (fun r_ -> {})", level_of, call)
    }

    fn actions_and_tables(&mut self) {
        self.own_locs();
        self.extern_calls();
        body::functions(self.x, &mut self.out);
        let mut fns: Vec<String> = Vec::new();
        // By the function of the action, which several productions can have, and the length of the
        // right-hand side: the action finds its symbols from the end
        let mut names: HashMap<(FunId, usize), String> = HashMap::new();
        for (p, a) in self.x.p.code.actions.iter().enumerate() {
            let n = self.g.prods[p].rhs.len();
            fns.push(match a {
                ProdAction::Accept => "ty_m_unit".into(),
                ProdAction::BuilderNil => "ty_m_empty".into(),
                ProdAction::Pick(j) if j + 1 == n => "ty_m_last".into(),
                ProdAction::Pick(j) => format!("(fun _ _ s _ _ -> {})", nth("s", n - 1 - j)),
                ProdAction::Freeze => "ty_m_freeze".into(),
                ProdAction::BuilderOne => "ty_m_single".into(),
                ProdAction::BuilderPush { list, elem } => format!("(fun v _ s _ _ -> {})", push(&nth("s", n - 1 - list), &nth("s", n - 1 - elem))),
                ProdAction::Run(f) => names.entry((*f, n)).or_insert_with(|| body::action(self.x, &format!("ty_a{}", p), self.x.p.code.fun(*f), n, &mut self.out)).clone(),
            });
        }
        if self.c.has_effects() {
            body::guards(self.x, &mut self.out);
        }
        let g = self.g;
        self.line("let ty_prod_fn : ty_action array = [|");
        for (p, f) in fns.iter().enumerate() {
            self.line(format!("  {}; (* {} *)", f, comment(&g.show_prod(p, None))));
        }
        self.line("|]");
        let folded = &self.tables.folded.prods;
        let of = (0..g.prods.len()).chain(folded.iter().map(|x| x.0));
        let lhs = g.prods.iter().map(|p| p.lhs).chain(folded.iter().map(|x| x.1));
        let lines = format!("let ty_prod_of = ty_unpack {}\nlet ty_prod_lhs = ty_unpack {}", pack(of.map(|p| p as i64)), pack(lhs.map(|n| n as i64)));
        self.line(lines);
        self.line(format!("let ty_prod_len = ty_unpack {}", pack(g.prods.iter().map(|p| p.rhs.len() as i64))));
        // The symbols by their distance from the top of the stack, nearest first
        let mut nesting = Vec::new();
        for (p, d) in g.prods.iter().zip(&self.x.p.nesting) {
            nesting.push(d.as_ref().map_or(0, |d| d.of.len() as i64 + 1));
            if let Some(d) = d {
                nesting.push(i64::from(d.adds));
                let mut of: Vec<i64> = d.of.iter().map(|j| (p.rhs.len() - 1 - j) as i64).collect();
                of.sort();
                nesting.extend(of);
            }
        }
        self.line(format!("let ty_prod_nesting = ty_groups {}", pack(nesting)));
        let names: Vec<String> = (0..g.terminals.len()).map(|i| if i == 0 { "end of input".to_string() } else { g.terminals[i].shown().to_string() }).collect();
        let s = self.strs(&names);
        self.line(format!("let ty_term_names = {}", s));
        self.line(format!("let ty_prefer = Array.map (fun x -> x <> 0) (ty_unpack {})", pack(g.prods.iter().map(|p| p.prefer as i64))));
        let ntn = crate::backend::nonterm_names(self.c, g);
        let s = self.strs(&ntn);
        self.line(format!("let ty_nt_names = {}", s));
        let lhs: Vec<String> = g.prods.iter().map(|pr| g.nonterms[pr.lhs].name.clone()).collect();
        let s = self.strs(&lhs);
        self.line(format!("let ty_prod_lhs_names = {}", s));
        let mut rhs = Vec::new();
        for pr in &g.prods {
            rhs.push(pr.rhs.len() as i64);
            for &x in &pr.rhs {
                rhs.push(self.intern(g.sym_name(x)));
            }
        }
        self.line(format!("let ty_prod_rhs_names = Array.map (Array.map (fun i -> ty_pool.(i))) (ty_groups {})", pack(rhs)));
        let r = crate::backend::repair_tables(self.c, self.g);
        self.line(format!("let ty_repair_terms = ty_unpack {}", pack(r.terms)));
        let flat: Vec<i64> = r.nts.iter().flat_map(|&(n, p)| [n as i64, p as i64]).collect();
        self.line(format!("let ty_repair_nts = (let a = ty_unpack {} in Array.init (Array.length a / 2) (fun i -> (a.(2 * i), a.(2 * i + 1))))", pack(flat)));
        self.line(format!("let ty_repair = {}", r.keep));
        self.line(format!("let ty_recovers = {}", r.recovers));
        self.line(format!("let ty_brackets = ty_unpack {}", pack(r.brackets)));
        if self.c.has_effects() {
            let k = &self.tables.classify;
            let hidden: Vec<String> = k.hidden.iter().map(|(h, b)| format!("({}, {})", h, b)).collect();
            let lines = format!(
                "let ty_bases = ty_unpack {}\nlet ty_width = {}\nlet ty_steps = {}\nlet ty_hidden = [| {} |]",
                pack(k.bases.iter().map(|&x| x as i64)),
                k.width,
                nums_literal(&k.steps, self.offset("TyReadStep")),
                hidden.join("; ")
            );
            self.line(lines);
        }
        self.line("");
        if !self.c.glr {
            let fast = super::runtime_for(FAST, self.c, self.dialects.is_some());
            let (loop_, run) = fast.split_once("(*@@ARMS@@*)\n").unwrap();
            let arms = self.arms(&fns);
            self.line("(* The reductions from this one on only pass a value on *)");
            self.line(format!("let ty_passing = {}", self.g.prods.len() + self.tables.folded.working));
            for part in [loop_, &arms, run] {
                self.out.push_str(part);
            }
            self.line("");
        }
        let l = &self.tables;
        let err_strings = |strings: Vec<&String>| {
            nums_literal(&Nums { bits: self.err_bits(), values: strings.into_iter().map(|s| self.pool_ix[s] as u64).collect() }, self.offset("TyErrString"))
        };
        let [act, goto] = self.cells();
        let shared = [
            ("act_cells", act.literal()),
            ("goto_cells", goto.literal()),
            ("kernel_off", nums_literal(&l.kernel_off, self.offset("TyKernelOff"))),
            ("kernel_items", nums_literal(&l.kernel_items, self.offset("TyKernelItem"))),
            ("err_expects", format!("ty_unpack {}", pack(l.errors.iter().map(|e| e.expects as i64)))),
            ("err_ctx", err_strings(l.errors.iter().map(|e| &e.ctx).collect())),
            ("err_bracket", format!("ty_unpack {}", pack(l.errors.iter().map(|e| e.bracket)))),
            ("err_inside", format!("ty_unpack {}", pack(l.errors.iter().map(|e| e.inside as i64)))),
            ("cats", nums_literal(&l.cats, self.offset("TyCat"))),
            ("cat_names", err_strings(l.cat_names.iter().collect())),
        ];
        // The tables of each configuration
        let fields = [("act_base", "TyActBase"), ("act_default", "TyActDefault"), ("goto_base", "TyGotoBase"), ("state_kernel", "TyStateKernel"), ("state_error", "TyStateError")];
        let mut configs = String::new();
        for (i, (s, (_, t))) in l.configs.iter().zip(&self.v.tables).enumerate() {
            let _ = writeln!(configs, "let ty_tables_{} : ty_tables = {{", i);
            for ((name, ty), x) in fields.iter().zip([&s.act_base, &s.act_default, &s.goto_base, &s.kernel, &s.error]) {
                let _ = writeln!(configs, "  {} = {};", name, nums_literal(x, self.offset(ty)));
            }
            let _ = writeln!(configs, "  reducing = {};\n  states = {};\n  copy_of = ty_unpack {};", s.reducing, s.kernel.values.len(), pack(s.copies.iter().map(|&x| x as i64)));
            if l.classify.fx {
                let _ = writeln!(configs, "  reads = {};", nums_literal(&l.classify.rows[i], self.offset("TyReadRow")));
                for f in ["bases", "width", "steps", "hidden", "guard"] {
                    let _ = writeln!(configs, "  {} = ty_{};", f, f);
                }
            }
            let mut extra = Vec::new();
            for ((s, k), codes) in crate::backend::glr_extra(self.c, t) {
                extra.extend([codes.len() as i64 + 2, s as i64, k as i64]);
                extra.extend(codes);
            }
            let _ = writeln!(configs, "  extra = ty_extra (Array.length ty_term_names) {};", pack(extra));
            let _ = writeln!(configs, "  strings = ty_pool;\n  max_depth = ty_max_depth;");
            for f in [
                "act_cells", "goto_cells", "kernel_off", "kernel_items", "err_expects", "err_ctx", "err_bracket", "err_inside", "cats", "cat_names",
                "prod_of", "prod_lhs", "prod_len", "prod_fn", "prod_nesting", "term_names", "prefer", "nt_names", "prod_lhs_names", "prod_rhs_names", "repair_terms", "repair_nts",
                "repair", "recovers", "brackets",
            ] {
                let _ = writeln!(configs, "  {} = {}{};", f, if shared.iter().any(|x| x.0 == f) { "ty_shared_" } else { "ty_" }, f);
            }
            configs.push_str("}\n\n");
        }
        for (name, value) in shared {
            let _ = writeln!(self.out, "let ty_shared_{} = {}", name, value);
        }
        self.line("");
        self.out.push_str(&configs);
        let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("ty_tables_{}", i)).collect();
        self.line(format!("let ty_all_tables : ty_tables array = [| {} |]", all.join("; ")));
        if !self.c.features.is_empty() {
            self.line(format!("let ty_by_config = ty_unpack {}", pack(self.v.by_config.iter().map(|&i| i as i64))));
            self.line("let ty_tables_of (f : features) : ty_tables = ty_all_tables.(ty_by_config.(ty_config f))");
        }
        self.line("");
    }

    /// What the parsing loop does to reduce by each production (`ty_reduce`). Productions for which it does the
    /// same share an arm. `fns`: their functions
    fn arms(&self, fns: &[String]) -> String {
        let read = if self.c.has_effects() { " read" } else { "" };
        let n = self.g.prods.len();
        let mut arms: Vec<(String, Vec<usize>, BTreeSet<usize>)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        let folded = self.tables.folded.prods.iter().enumerate().map(|(i, &(p, lhs))| (n + i, p, lhs));
        for (number, p, lhs) in self.g.prods.iter().enumerate().map(|(i, p)| (i, i, p.lhs)).chain(folded) {
            let len = self.g.prods[p].rhs.len();
            let action = &self.x.p.code.actions[p];
            if *action == ProdAction::Accept {
                continue;
            }
            let mut arm = String::new();
            // The cells of the symbols before the last one, from the top, and the one below them all
            if len == 0 {
                arm += "    let b0 = { ty_s = state; ty_v = v; ty_l = l; ty_d = d; ty_b = below } in\n";
            }
            for i in 2..=len {
                let _ = writeln!(arm, "    let b{} = {}.ty_b in", i, if i == 2 { "below".into() } else { format!("b{}", i - 1) });
            }
            let cell = |i: usize| if i == 1 { "below".to_string() } else { format!("b{}", i) };
            let (loc, at) = match len {
                0 => ("loc", "ty_empty_loc l.end_".to_string()),
                1 => ("l", String::new()),
                _ => ("loc", format!("if ty_is_empty {0}.ty_l then ty_stack_loc below {1} l else ty_range_loc {0}.ty_l l", cell(len - 1), len - 1)),
            };
            if !at.is_empty() {
                let _ = writeln!(arm, "    let loc = {} in", at);
            }
            // By the distance from the top
            let nesting = self.x.p.nesting[p].as_ref();
            let mut of: Vec<usize> = nesting.iter().flat_map(|d| d.of.iter().map(|j| len - 1 - j)).collect();
            of.sort();
            of.dedup();
            let depths: Vec<String> = of.iter().map(|&i| if i == 0 { "d".to_string() } else { format!("{}.ty_d", cell(i)) }).collect();
            let deepest = depths.split_first().map_or("0".to_string(), |(first, rest)| rest.iter().fold(first.clone(), |a, b| format!("(ty_max {} {})", a, b)));
            let adds = nesting.is_some_and(|d| d.adds);
            let depth = match nesting {
                None if len == 1 => "d".to_string(),
                None => "0".into(),
                Some(_) if adds => {
                    let stop = if read.is_empty() { format!("ty_too_deep c toks tok state v l d below prod {}", loc) } else { "Fast_stopped".into() };
                    let _ = writeln!(arm, "    let deep = {} + 1 in\n    if deep > c.ft.max_depth then {} else", deepest, stop);
                    "deep".into()
                }
                Some(_) => deepest,
            };
            // The value and the location on the stack of a symbol, by the distance from the top
            let value = |i: usize| if i == 0 { "v".to_string() } else { format!("{}.ty_v", cell(i)) };
            let (value, fails) = match action {
                ProdAction::Accept => unreachable!(),
                ProdAction::BuilderNil => ("(Obj.repr [])".to_string(), false),
                ProdAction::Pick(j) => (value(len - 1 - j), false),
                ProdAction::Freeze => ("(Obj.repr (List.rev (Obj.obj v : Obj.t list)))".into(), false),
                ProdAction::BuilderOne => ("(Obj.repr [ v ])".into(), false),
                ProdAction::BuilderPush { list, elem } => (format!("({})", push(&value(len - 1 - list), &value(len - 1 - elem))), false),
                ProdAction::Run(f) => (
                    format!("({} v l {} {} c.fx)", fns[p], if len == 0 { "b0" } else { "below" }, loc),
                    self.x.p.code.fun(*f).flags.fails.holds(self.x.policy.int),
                ),
            };
            let value = if fails {
                let stop = if read.is_empty() { "ty_failed c toks tok state v l d below prod m at" } else { "Fast_stopped" };
                let _ = writeln!(arm, "    (match {} with\n    | exception Ty_error (m, at) -> {}\n    | value ->", value, stop);
                "value".to_string()
            } else {
                value
            };
            let from = if len == 0 { "state".to_string() } else { format!("{}.ty_s", cell(len)) };
            let _ = writeln!(arm, "    ty_loop c toks tok{} (ty_goto_known c.ft {} @) {} {} {} {}{}", read, from, value, loc, depth, if len == 0 { "b0".into() } else { cell(len) }, if fails { ")" } else { "" });
            let at = *index.entry(arm).or_insert_with_key(|arm| {
                arms.push((arm.clone(), vec![], BTreeSet::new()));
                arms.len() - 1
            });
            arms[at].1.push(number);
            arms[at].2.insert(lhs);
        }
        let mut out = String::new();
        for (arm, prods, lhs) in arms {
            let mut it = lhs.iter();
            let nt = match (it.next(), it.next()) {
                (Some(nt), None) => nt.to_string(),
                _ => "(Array.unsafe_get c.ft.prod_lhs prod)".into(),
            };
            let names: Vec<String> = prods.iter().map(|p| p.to_string()).collect();
            let _ = write!(out, "  | {} ->\n{}", names.join(" | "), arm.replace('@', &nt));
        }
        out
    }

    /// The width of the indexes of `errors`' strings in the pool
    fn err_bits(&self) -> u32 {
        Nums::of([self.err_strings]).bits
    }

    fn cells(&self) -> [CellTable; 2] {
        let g = self.g;
        [CellTable::new("act", &self.tables.act, g.terminals.len(), self.default_code()), CellTable::new("goto", &self.tables.goto, g.nonterms.len(), 0)]
    }

    /// Stands for `act_default` of the state
    fn default_code(&self) -> i64 {
        -((self.g.prods.len() + self.tables.folded.prods.len()) as i64) - 2
    }

    /// The offset of the numbers of a table in the literals, by the name of its element type
    fn offset(&self, name: &str) -> u64 {
        let l = &self.tables;
        let configs = |f: fn(&StateLayout) -> &Nums| l.configs.iter().map(f).collect::<Vec<_>>();
        let lex = |f: fn(&LexLayout) -> &Nums| self.lex.iter().map(f).collect::<Vec<_>>();
        let tables = match name {
            "TyActBase" => configs(|s| &s.act_base),
            "TyActDefault" => configs(|s| &s.act_default),
            "TyGotoBase" => configs(|s| &s.goto_base),
            "TyStateKernel" => configs(|s| &s.kernel),
            "TyStateError" => configs(|s| &s.error),
            "TyKernelOff" => vec![&l.kernel_off],
            "TyKernelItem" => vec![&l.kernel_items],
            "TyCat" => vec![&l.cats],
            "TyLexClass" => lex(|l| &l.class),
            "TyLexTrans" => lex(|l| &l.trans),
            "TyLexAccept" => lex(|l| &l.accept),
            "TyReadRow" => l.classify.rows.iter().collect(),
            "TyReadStep" => vec![&l.classify.steps],
            "TyErrString" => return offset(self.err_bits(), self.err_strings as u64),
            _ => panic!("no such table: {}", name),
        };
        let max = tables.iter().flat_map(|t| &t.values).max().copied().unwrap_or(0);
        offset(tables.first().map_or(8, |t| t.bits), max)
    }

    /// The functions that read the tables in place, in the widths of this spec: `ty_act_base s i`, ...
    fn number_functions(&self) -> String {
        let mut o = String::from("\n(* The tables, each in the narrowest type that holds it *)\n");
        let types = layout::number_types(&self.tables, self.lex.as_ref()).into_iter().chain([("TyErrString", self.err_bits())]);
        for (name, bits) in types.filter(|(name, _)| !name.ends_with("Cell")) {
            // States and what the tables hold are valid indexes
            let checked = !["TyActBase", "TyActDefault", "TyGotoBase", "TyLexClass", "TyLexTrans", "TyLexAccept", "TyReadRow", "TyReadStep"].contains(&name);
            let _ = writeln!(o, "let[@inline] {} (s : string) (i : int) : int = {}", super::snake_case(name), read(bits, checked, "i", self.offset(name) as i64));
        }
        for cells in self.cells() {
            o.push_str(&cells.readers());
        }
        let _ = writeln!(o, "let ty_act_default_code = {}", self.default_code());
        o
    }

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        self.convert_fn();
        let l = self.lex.as_ref().unwrap();
        let mut o = String::new();
        for (name, ty, x) in [("class", "TyLexClass", &l.class), ("trans", "TyLexTrans", &l.trans), ("accept", "TyLexAccept", &l.accept)] {
            let _ = writeln!(o, "let ty_shared_lex_{} = {}", name, nums_literal(x, self.offset(ty)));
        }
        let nums = |x: &[usize]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>().join("; ");
        if c.uses_contexts() {
            let special: Vec<String> = l.special.iter().map(|s| format!("({}, {}, {})", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| ml_str(n)).collect();
            let _ = writeln!(o, "let ty_shared_special = [| {} |]\nlet ty_shared_contexts = [| {} |]", special.join("; "), names.join("; "));
        }
        let start = |s: &Vec<usize>| {
            let mut more = String::new();
            if !c.kept.is_empty() {
                let _ = write!(more, "; kinds = {}", self.g.terminals.len());
            }
            if c.uses_contexts() {
                let _ = write!(more, "; special_from = {}; special = ty_shared_special; starts = [| {} |]; contexts = ty_shared_contexts", l.special_from, nums(s));
            }
            format!("{{ byte_class = ty_shared_lex_class; num_classes = {}; trans = ty_shared_lex_trans; accept = ty_shared_lex_accept; start_state = {}{} }}", l.num_classes, s[0], more)
        };
        let all: Vec<String> = l.context_starts.iter().map(start).collect();
        let _ = writeln!(o, "let ty_all_lexers : ty_lex_tables array = [|\n  {};\n|]", all.join(";\n  "));
        self.out.push_str(&o);
        if c.tokens_vary {
            self.line(format!("let ty_lex_by_config = ty_unpack {}", pack(c.lexer_by_config.iter().map(|&i| i as i64))));
            self.line("let ty_lexer_of (f : features) : ty_lex_tables = ty_all_lexers.(ty_lex_by_config.(ty_config f))");
        }
        self.line("");
        let Some(d) = &self.dialects else { return };
        let [holds, prods, live, terms, skips, tries] = layout::dialect_nums(d, self.lex.as_ref().unwrap()).map(|n| pack(n.values.iter().map(|&x| x as i64)));
        let mut o = String::from("let ty_dialects : ty_dialects = {\n  d_tables = (fun k -> ty_all_tables.(ty_by_config.(k)));\n");
        let states: Vec<String> = self.v.by_config.iter().map(|&t| self.tables.configs[t].goto_base.values.len().to_string()).collect();
        let _ = writeln!(o, "  d_states = [| {} |];", states.join("; "));
        let _ = writeln!(o, "  d_lexer = (fun {});\n  d_whens = [|", if c.tokens_vary { "k -> ty_all_lexers.(ty_lex_by_config.(k))" } else { "_ -> ty_all_lexers.(0)" });
        for w in &d.conditions {
            let _ = writeln!(o, "    ({}, {});", ml_str(&w.what), ml_str(&w.text));
        }
        let _ = writeln!(o, "  |];\n  d_holds = ty_unpack {};\n  d_prods = ty_unpack {};\n  d_live = ty_unpack {};\n  d_terms = ty_unpack {};", holds, prods, live, terms);
        let _ = writeln!(o, "  d_skips = (let a = ty_unpack {} in List.init (Array.length a / 2) (fun i -> (a.(2 * i), a.((2 * i) + 1))));\n  d_tries = ty_unpack {};\n}}\n", skips, tries);
        self.out.push_str(&o);
    }

    fn convert_fn(&mut self) {
        self.line("let ty_convert (kind : int) (s : string) (l : loc) (x : externs) : Obj.t =");
        self.line("  match kind with");
        for (code, k, convert) in layout::conversions(self.c) {
            let tok = &self.c.tokens[k];
            let body = match Some(convert) {
                None => continue,
                Some(Convert::Identity) => "Obj.repr s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "Obj.repr (ty_int_of_string s l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "Obj.repr (ty_float_of_string s l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => format!("Obj.repr ({})", body::call(self.x, self.x.p.code.tokens[k], &["s".into()], || "l".into(), "x")),
                Some(Convert::Extern(i)) => format!("Obj.repr (ty_x_{} x l s)", self.x.p.names.externs[i]),
            };
            self.line(format!("  | {} -> {} (* {} *)", code, body, comment(&tok.display())));
        }
        self.line("  | _ -> ty_unit");
        self.line("");
    }

    /// The exception of the parse functions. The value beside the errors has the type of one of the start
    /// rules: a polymorphic variant tells which
    fn parse_error(&mut self, d: &str) {
        let names = &self.x.p.names;
        let values: Vec<String> = self
            .g
            .starts
            .iter()
            .enumerate()
            .map(|(k, &(rule, _))| format!("{} of {}", partial(&names.starts[k].base), self.x.ml(self.x.p.rules[rule])))
            .collect();
        self.line("(** Raised by the parse functions if the input has errors. The tag of [value] is the start rule. *)");
        self.line(format!("exception Parse_error of ({}, [ {} ]) parse_error", d, values.join(" | ")));
        self.line("");
        self.line("let () =");
        self.line("  Printexc.register_printer (function");
        self.line("    | Parse_error e -> Some (\"Parse_error(\" ^ string_of_parse_error e ^ \")\")");
        self.line("    | _ -> None)");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let x = self.x;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        let diags = c.diagnostic_type.is_some();
        let d = x.diag();
        // Optional and labeled parameters, as declared and as passed on
        let mut params = String::from(" ?(max_errors = ty_max_errors) ?(max_depth = ty_max_depth)");
        let mut pass = String::from(" ~max_errors ~max_depth");
        if multi {
            params.push_str(" ?(features = default_features)");
            pass.push_str(" ~features");
        }
        if diags {
            params.push_str(" ?(levels = default_levels)");
            pass.push_str(" ~levels");
        }
        if c.glr {
            params.push_str(" ?(glr_limit = ty_glr_limit)");
            pass.push_str(" ~glr_limit");
        }
        let fx = c.has_effects();
        let states = x.p.names.states.clone();
        if !states.is_empty() {
            let _ = write!(params, " ?(states : {} option)", states);
            pass.push_str(" ?states");
        }
        let _ = write!(params, " ?(reports : {} report list ref option)", d);
        pass.push_str(" ?reports");
        let (xparam, xpass, xval) = if has_ext { (" ~(externs : externs)", " ~externs", "externs") } else { ("", "", "()") };
        let tables = if multi { "(ty_tables_of features)" } else { "ty_tables_0" };
        let lex = if c.tokens_vary { "(ty_lexer_of features)" } else { "ty_all_lexers.(0)" };
        // A token is read when the parser needs it, so it dies young; but all are converted before any
        // action runs if an extern would see the difference
        let listed = layout::conversions(c).iter().any(|x| match x.2 {
            Convert::Extern(_) => true,
            Convert::Expr(k) => !self.x.p.code.fun(self.x.p.code.tokens[k]).flags.externs.is_empty(),
            _ => false,
        });
        let skipped = if c.kept.is_empty() { "" } else { " skipped" };
        let source = |lex: &str| {
            let source = format!("(ty_lex {} ty_convert text {}{})", lex, xval, skipped);
            let source = match listed {
                true => format!("(ty_listed (ty_tokens {}))", source),
                false => format!("{{ ty_list = []; ty_more = {} }}", source),
            };
            // With effects, a parse may start again
            if fx { format!("(fun () -> {})", source) } else { source }
        };
        let src_ty = if fx { "unit -> ty_input" } else { "ty_input" };
        // The states that a parse starts with
        let init = format!("initial_states{} ()", if has_ext { " ~externs" } else { "" });
        let given = match self.init_fails() {
            true => format!("match (match states with Some s -> Ok s | None -> {}) with", init),
            false => format!("let states = match states with Some s -> s | None -> {} in", init),
        };
        self.initial_states();
        self.parse_error(d);
        if !c.lexers.is_empty() {
            let mut fp = if c.tokens_vary { " ?(features = default_features)" } else { "" }.to_string();
            if c.kept.is_empty() {
                self.line("(** Split the input into tokens. The last token is EOF; lexical errors become ERROR tokens. *)");
            } else {
                self.line("(** Split the input into tokens. The last token is EOF; lexical errors become ERROR tokens. [skipped] gets");
                self.line("    what the skips with names matched. *)");
                fp.push_str(" ?(skipped : skipped_list option)");
            }
            self.line(format!("let tokenize{}{} (text : string) : token list =", fp, xparam));
            self.line(format!("  ty_tokens (ty_lex {} ty_convert text {}{})", lex, xval, skipped));
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ty = x.p.rules[rule];
            let ret = x.ml(ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = &x.p.names.starts[k].base;
            let (run_fn, max) = if c.glr { ("ty_glr_run", "max_errors glr_limit") } else { ("ty_run", "max_errors") };
            // `levels` and `externs` are in scope in the check
            let ext_let = if has_ext { "" } else { "  let externs = () in\n" };
            // (With other dialects, the source is a function that parses)
            let given_ty = match (self.dialects.is_some(), fx) {
                (false, _) => src_ty.to_string(),
                (_, fx) => format!("{} -> (Obj.t option * syntax_error list) * {} report list", if fx { "ty_states" } else { "unit" }, d),
            };
            self.line(format!("let ty_parse_{}{}{} (input : {}) : {} =", base, params, xparam, given_ty, ret));
            self.out.push_str(ext_let);
            let run = format!("{} {} {} input {} max_depth {}", run_fn, tables, state, max, xval);
            let (run, result, failed) = match self.dialects.is_some() {
                true => ("input".to_string(), "(v, errors), first", "((None, [ e ]), [])"),
                false => (run, "v, errors", "(None, [ e ])"),
            };
            if !fx {
                self.line(format!("  let {} = {} in", result, if self.dialects.is_some() { "input ()" } else { &run }));
            } else if states.is_empty() {
                self.line(format!("  let {} = {} () in", result, run));
            } else if self.init_fails() {
                self.line(format!("  let {} =", result));
                self.line(format!("    {}", given));
                self.line(format!("    | Error e -> {}", failed));
                self.line(format!("    | Ok states -> {} states", run));
                self.line("  in");
            } else {
                self.line(format!("  {}", given));
                self.line(format!("  let {} = {} states in", result, run));
            }
            self.line(format!("  let value : {} option = Option.map Obj.obj v in", ret));
            match r.check {
                _ if self.dialects.is_some() => {
                    let check = r.check.map_or("[]".to_string(), |f| format!("match value with Some v -> {} | None -> []", self.run_check(f, "v")));
                    self.line(format!("  let diagnostics = first @ {} in", if r.check.is_some() { format!("({})", check) } else { check }));
                    self.line("  Option.iter (fun r -> r := !r @ diagnostics) reports;");
                }
                Some(f) => {
                    self.line(format!("  let diagnostics = match value with Some v -> {} | None -> [] in", self.run_check(f, "v")));
                    self.line("  Option.iter (fun r -> r := !r @ diagnostics) reports;");
                }
                None => self.line("  let diagnostics = [] in"),
            }
            self.line("  match value with");
            self.line("  | Some v when ty_fine errors diagnostics -> v");
            self.line(format!("  | _ -> raise (Parse_error {{ errors; diagnostics; value = Option.map (fun v -> {} v) value }})", partial(base)));
            self.line("");
            if !c.lexers.is_empty() {
                self.line(format!("(** Parse the whole input as [{}]. Raises [Parse_error] if it has errors. *)", r.name));
                let sp = if c.kept.is_empty() { "" } else { " ?(skipped : skipped_list option)" };
                if self.dialects.is_some() {
                    self.line("(* [lenient]: if the text is of another dialect, parse it as that, and report at this level what is not of the");
                    self.line("   one that [features] chooses. Without it these are syntax errors. *)");
                    self.line(format!("let parse_{}{} ?(lenient : Level.t option){}{} (text : string) : {} =", base, params, sp, xparam, ret));
                    if !has_ext {
                        self.line("  let externs = () in");
                    }
                    let (arg, pass_states) = if fx { ("states", " states") } else { ("()", "") };
                    self.line(format!("  let source {} {} =", if c.kept.is_empty() { "_" } else { "again" }, if c.tokens_vary { "config" } else { "_" }));
                    if !c.kept.is_empty() {
                        self.line("    let skipped = if again then None else skipped in");
                    }
                    self.line(format!("    {}", source(if c.tokens_vary { "ty_all_lexers.(ty_lex_by_config.(config))" } else { "ty_all_lexers.(0)" })));
                    self.line("  in");
                    self.line(format!("  let parse {} =", arg));
                    self.line(format!("    let run t input = {} t {} input {} max_depth externs{} in", run_fn, state, max, pass_states));
                    self.line(format!("    ty_run_dialects run ty_dialects (ty_config features) {} text source max_errors ({}, max_depth) externs{} lenient", state, if c.glr { "glr_limit" } else { "0" }, pass_states));
                    self.line("  in");
                    self.line(format!("  ty_parse_{}{}{} parse", base, pass, xpass));
                } else {
                    self.line(format!("let parse_{}{}{}{} (text : string) : {} =", base, params, sp, xparam, ret));
                    self.line(format!("  ty_parse_{}{}{} {}", base, pass, xpass, source(lex)));
                }
                self.line("");
            }
            self.line("(** Parse a token sequence produced by an external lexer; it may leave out EOF (kind 0) at the end.");
            self.line("    ERROR tokens are reported as errors. *)");
            self.line(format!("let parse_{}_tokens{}{} (tokens : token list) : {} =", base, params, xparam, ret));
            if self.dialects.is_some() {
                let (arg, pass_states, thunk) = if fx { ("states", " states", "fun () -> ") } else { ("()", "", "") };
                self.line(format!("  let parse {} = ({} {} {} ({}ty_listed tokens) {} max_depth {}{}, []) in", arg, run_fn, tables, state, thunk, max, xval, pass_states));
                self.line(format!("  ty_parse_{}{}{} parse", base, pass, xpass));
            } else {
                self.line(format!("  ty_parse_{}{}{} ({}ty_listed tokens)", base, pass, xpass, if fx { "fun () -> " } else { "" }));
            }
            self.line("");
            if let Some(f) = r.check {
                let lp = if diags { " ?(levels = default_levels)" } else { "" };
                self.line(format!("(** What [#[check]] reports on a value of [{}], in the order it reports it. An error", r.name));
                self.line("    raised in the check function ([fail]) is the last report, an error. *)");
                self.line(format!("let check_{}{}{} (value : {}) : {} report list =", base, lp, xparam, ret, d));
                self.out.push_str(ext_let);
                self.line(format!("  {}", self.run_check(f, "value")));
                self.line("");
            }
            self.line(format!("(** The canonical S-expression of a value of [{}] (an option is shown as its value). *)", r.name));
            self.line(format!("let to_sexp_{} (v : {}) : string = {}", base, ret, self.top_sexp(ty)));
            self.line("");
            if c.glr {
                continue;
            }
            let fp = if multi { " ?(features = default_features)" } else { "" };
            let sp = if states.is_empty() { String::new() } else { format!(" ?(states : {} option)", states) };
            self.line(match states.is_empty() {
                true => "(** Entry point of the checkpoint API. *)",
                false => "(** Entry point of the checkpoint API. [states]: of the handlers, else [initial_states]. *)",
            });
            self.line(format!("let start_{}{}{}{} () : {} checkpoint =", base, fp, sp, xparam, ret));
            let start = format!("ty_start {} {} {}", tables, state, xval);
            if !fx {
                self.line(format!("  {}", start));
            } else if states.is_empty() {
                self.line(format!("  {} ()", start));
            } else if self.init_fails() {
                self.line(format!("  {}", given));
                self.line("  | Error e -> Rejected (e, [ e ])");
                self.line(format!("  | Ok states -> {} states", start));
            } else {
                self.line(format!("  {}", given));
                self.line(format!("  {} states", start));
            }
            self.line("");
        }
    }
}
