//! OCaml backend: generates a single OCaml module (`calc.ml`, module `Calc`) with the types, lexer,
//! parser tables, runtime and the public API (`parse_<start>`, `try_parse_<start>`,
//! `start_<start>`, `tokenize`, `sexp_<type>`). Standard library only (OCaml 4.14+).
//!
//! Types map to OCaml's own: variants (with a location: `'k node = { kind; loc }`), records,
//! `int` (or `int64` with `OcamlOptions::int64`), `float`, `string`, `list`, `option` and tuples. Semantic values on the stack are
//! `Obj.t`, as in Menhir's table back end; the API is typed.
//!
//! Actions are OCaml expressions. OCaml evaluates the operands of an application, a constructor
//! or a tuple right to left, so operands that may fail or report are bound with `let` first, in
//! source order (`Fx::args`); everything else is left as written.

use super::layout::{self, Cells, LexLayout, Nums, ParseLayout, StateLayout};
use super::{camel_case, snake_case, terminal_idents, OutputFile};
use crate::ast::{BinOp, UnOp};
use crate::elab::texpr::{Callee, TArm, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeId, TypeKind};
use crate::elab::{Checked, Convert};
use crate::grammar::{Grammar, ProdAction, SlotSrc, UserAction, Variants, FIRST_TOKEN};
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

pub mod style;

const RUNTIME: &str = include_str!("runtime.ml");
const INT_NATIVE: &str = include_str!("native.ml");
const INT_INT64: &str = include_str!("int64.ml");

/// Options of the OCaml generator (`polyacc build -t ocaml --opt int=int64`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OcamlOptions {
    /// Pact's `int` is `int64` (bit-identical with the other targets) instead of OCaml's 63-bit
    /// `int`, where a result that does not fit is the action error "integer overflow"
    pub int64: bool,
}

impl OcamlOptions {
    /// Set an option from `--opt key=value`
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), String> {
        match (key, value) {
            ("int", "int") => self.int64 = false,
            ("int", "int64") => self.int64 = true,
            ("int", v) => return Err(format!("unknown value `{}` for the OCaml option `int` (int or int64)", v)),
            (k, _) => return Err(format!("unknown OCaml option `{}` (the options are: int=int|int64)", k)),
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
    "syntax_error", "diagnostic_info", "report", "parse_result", "token", "env", "element", "item", "handling_error", "checkpoint",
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
const STDLIB_MODULES: &[&str] = &[
    "stdlib", "list", "array", "string", "bytes", "char", "int", "int32", "int64", "float", "option", "result", "seq", "hashtbl",
    "map", "set", "buffer", "printf", "format", "obj", "lazy", "uchar", "fun", "sys", "printexc", "bool", "unit", "lexing",
    "parsing", "queue", "stack", "scanf", "random", "filename", "gc", "weak", "ephemeron", "digest", "complex", "either", "in_channel",
    "out_channel", "camlinternal_format", "std_exit",
];

/// Constructs that cannot be represented by the OCaml backend (none so far).
pub fn unsupported(c: &Checked, _g: &Grammar) -> Vec<String> {
    super::effects_unsupported(c, "OCaml")
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    generate_with(c, g, v, &OcamlOptions::default())
}

pub fn generate_with(c: &Checked, g: &Grammar, v: &Variants, opts: &OcamlOptions) -> OutputFile {
    let mut names = Names::new(c, g);
    names.int64 = opts.int64;
    let tables = layout::parse_layout(c, g, v);
    let lex = (!c.lexers.is_empty()).then(|| layout::lex_layout(c));
    let mut e = Emitter { c, g, v, n: &names, out: String::new(), pool: Vec::new(), pool_ix: HashMap::new(), tables, lex, err_strings: 0 };
    for r in e.tables.errors.clone() {
        e.intern(&r.ctx);
    }
    for s in e.tables.cat_names.clone() {
        e.intern(&s);
    }
    e.err_strings = e.pool.len();
    e.emit_all();
    OutputFile { path: format!("{}.ml", module_name(&c.name)), contents: e.out }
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

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Enum,
    Variant,
    Record,
    SyntaxError,
    Pending,
}

struct Names {
    /// TypeId -> OCaml type name
    ty: Vec<String>,
    /// TypeId -> the type of a variant's constructors (`expr_kind`)
    kind_ty: Vec<String>,
    /// (TypeId, constructor) -> OCaml constructor
    ctor: HashMap<(TypeId, usize), String>,
    /// Terminal -> `tok_*` value
    term: Vec<String>,
    kinds: Vec<Kind>,
    /// The type of each enumerated feature (empty for booleans)
    feature_ty: Vec<String>,
    /// The diagnostics' type in reports: `diagnostic`, or `unit` without declarations
    diag: String,
    /// `int` is `int64` (else OCaml's `int`)
    int64: bool,
    /// From `crate::emit`: the names of externs, features, levels and start rules
    public: crate::emit::Names,
}

/// The OCaml constructors of a variant type that have their own `loc: loc` field, and whether
/// that is all of them
fn own_loc_ctors(c: &Checked, n: &Names, id: TypeId) -> (Vec<String>, bool) {
    let TypeKind::Variant(cs) = &c.types.get(id).kind else {
        return (vec![], false);
    };
    let own: Vec<String> = cs
        .iter()
        .enumerate()
        .filter(|(_, ct)| matches!(&ct.payload, Payload::Record(fs) if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc)))
        .map(|(k, _)| n.ctor[&(id, k)].clone())
        .collect();
    let all = own.len() == cs.len();
    (own, all)
}

fn ident_ok(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '\'' { c } else { '_' }).collect();
    if s.is_empty() || s.starts_with(|c: char| c.is_ascii_digit()) {
        format!("x{}", s)
    } else {
        s
    }
}

impl Names {
    fn new(c: &Checked, g: &Grammar) -> Names {
        let mut taken: HashSet<String> = RESERVED_TYPES.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        let mut claim = |base: String| {
            let mut cand = ident_ok(&base);
            if cand.starts_with("ty_") || cand.starts_with('_') {
                cand = format!("u{}", cand);
            }
            while taken.contains(&cand) {
                cand.push('_');
            }
            taken.insert(cand.clone());
            cand
        };
        let (mut ty, mut kind_ty, mut kinds) = (vec![], vec![], vec![]);
        for (i, d) in c.types.decls.iter().enumerate() {
            let kind = if TypeId(i as u32) == c.syntax_error_type {
                Kind::SyntaxError
            } else {
                match &d.kind {
                    TypeKind::Variant(_) if d.is_enum() => Kind::Enum,
                    TypeKind::Variant(_) => Kind::Variant,
                    TypeKind::Record(_) => Kind::Record,
                    TypeKind::Pending => Kind::Pending,
                }
            };
            kinds.push(kind);
            if kind == Kind::SyntaxError {
                ty.push("syntax_error".into());
                kind_ty.push(String::new());
                continue;
            }
            let base = claim(snake_case(&d.name).to_ascii_lowercase());
            kind_ty.push(if kind == Kind::Variant { claim(format!("{}_kind", base)) } else { String::new() });
            ty.push(base);
        }
        let mut ctor = HashMap::new();
        let mut ctaken: HashSet<String> = RESERVED_CTORS.iter().map(|s| s.to_string()).collect();
        for (i, d) in c.types.decls.iter().enumerate() {
            if let TypeKind::Variant(cs) = &d.kind {
                for (k, ct) in cs.iter().enumerate() {
                    let mut n = ident_ok(&ct.name);
                    while ctaken.contains(&n) {
                        n.push('_');
                    }
                    ctaken.insert(n.clone());
                    ctor.insert((TypeId(i as u32), k), n);
                }
            }
        }
        let feature_ty = c.features.iter().map(|f| if f.is_bool() { String::new() } else { claim(snake_case(&f.name)) }).collect();
        let mut tused = HashSet::new();
        let term = terminal_idents(g, c)
            .into_iter()
            .map(|t| {
                let mut n = format!("tok_{}", t.to_ascii_lowercase());
                while !tused.insert(n.clone()) {
                    n.push('_');
                }
                n
            })
            .collect();
        let diag = c.diagnostic_type.map_or("unit".to_string(), |d| ty[d.0 as usize].clone());
        Names { ty, kind_ty, ctor, term, kinds, feature_ty, diag, int64: false, public: crate::emit::names(c, g, &style::OcamlStyle) }
    }

    fn kind(&self, id: TypeId) -> Kind {
        self.kinds[id.0 as usize]
    }

    fn field(name: &str) -> String {
        let f = ident_ok(&snake_case(name)).to_ascii_lowercase();
        if KEYWORDS.contains(&f.as_str()) || f.starts_with("ty_") {
            format!("{}_", f)
        } else {
            f
        }
    }

    fn record_fields(c: &Checked, ty: TypeId) -> Vec<String> {
        crate::emit::field_names(c.types.record_fields(ty).unwrap(), false, |f, _, _| Self::field(f))
    }

    /// Of a constructor whose fields have names
    fn ctor_fields(fs: &[crate::elab::types::Field]) -> Vec<String> {
        crate::emit::field_names(fs, true, |f, _, _| Self::field(f))
    }

    /// The OCaml type of `t`
    fn ml(&self, t: &Ty) -> String {
        match t {
            Ty::Int => if self.int64 { "int64" } else { "int" }.into(),
            Ty::Float => "float".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "string".into(),
            Ty::Loc => "loc".into(),
            Ty::Unit => "unit".into(),
            Ty::Named(id) => self.ty[id.0 as usize].clone(),
            Ty::List(x) => format!("{} list", self.ml_atom(x)),
            Ty::Option(x) => format!("{} option", self.ml_atom(x)),
            Ty::Map(k, v) => format!("({}, {}) Pmap.t", self.ml(k), self.ml(v)),
            Ty::Tuple(ts) => format!("({})", ts.iter().map(|t| self.ml_atom(t)).collect::<Vec<_>>().join(" * ")),
            Ty::Var(_) | Ty::Error => "unit".into(),
        }
    }

    /// `ml` parenthesized where needed as an operand of `*` or a type constructor
    fn ml_atom(&self, t: &Ty) -> String {
        match t {
            Ty::List(_) | Ty::Option(_) => format!("({})", self.ml(t)),
            _ => self.ml(t),
        }
    }

    /// A function `t -> string` giving the canonical S-expression
    fn sexp_fn(&self, t: &Ty) -> String {
        match t {
            Ty::Int => "ty_sexp_int".into(),
            Ty::Float => "ty_sexp_float".into(),
            Ty::Bool => "ty_sexp_bool".into(),
            Ty::String => "ty_sexp_str".into(),
            Ty::Loc => "ty_sexp_loc".into(),
            Ty::Unit => "ty_sexp_unit".into(),
            Ty::Named(id) => format!("sexp_{}", self.ty[id.0 as usize]),
            Ty::List(x) => format!("(ty_sexp_list {})", self.sexp_fn(x)),
            Ty::Option(x) => format!("(ty_sexp_option {})", self.sexp_fn(x)),
            Ty::Map(k, v) => format!("(ty_sexp_map {} {})", self.sexp_fn(k), self.sexp_fn(v)),
            Ty::Tuple(ts) => {
                let vs: Vec<String> = (0..ts.len()).map(|i| format!("t{}", i)).collect();
                let parts: Vec<String> = ts.iter().zip(&vs).map(|(t, v)| format!("{} {}", self.sexp_fn(t), v)).collect();
                format!("(fun ({}) -> ty_sexp_tuple [{}])", vs.join(", "), parts.join("; "))
            }
            Ty::Var(_) | Ty::Error => "ty_sexp_unit".into(),
        }
    }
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

/// An integer literal (`int64` mode)
fn ml_int(n: i64) -> String {
    if n == i64::MIN {
        "Int64.min_int".into()
    } else if n < 0 {
        format!("({}L)", n)
    } else {
        format!("{}L", n)
    }
}

/// Whether `n` is an OCaml `int` (63 bits)
fn fits_int(n: i64) -> bool {
    (-(1i64 << 62)..(1i64 << 62)).contains(&n)
}

/// An integer literal in native mode (`n` fits)
fn ml_native_int(n: i64) -> String {
    if n < 0 {
        format!("({})", n)
    } else {
        n.to_string()
    }
}

/// Whether a pattern contains an integer literal that no OCaml `int` can equal
fn has_wide_int(p: &TPat) -> bool {
    match p {
        TPat::Int(v) => !fits_int(*v),
        TPat::Tuple(ps) | TPat::Ctor { args: ps, .. } | TPat::Record { fields: ps, .. } => ps.iter().any(has_wide_int),
        TPat::Cons(a, b) => has_wide_int(a) || has_wide_int(b),
        TPat::Some(a) | TPat::As(_, a) => has_wide_int(a),
        _ => false,
    }
}

fn ml_int_pat(n: i64) -> String {
    if n < 0 {
        format!("({}L)", n)
    } else {
        format!("{}L", n)
    }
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

// ---------------- Whole file ----------------

struct Emitter<'a> {
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    n: &'a Names,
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
        format!("let ty_{0}_col (s : string) (i : int) : int = {1}\nlet ty_{0}_code (s : string) (i : int) : int = {2}\n", self.name, col, code)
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
        let (base, engine) = RUNTIME.split_once("(*@@ENGINE@@*)").unwrap();
        let numbers = self.number_functions();
        self.out.push_str(&base.replace("(*@@INT@@*)\n", if self.n.int64 { INT_INT64 } else { INT_NATIVE }).replace("(*@@NUMBERS@@*)\n", &numbers));
        self.line("");
        self.token_kinds();
        self.types();
        self.externs();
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
        for (i, name) in self.n.term.clone().iter().enumerate() {
            let disp = self.g.terminals[i].name.replace("*)", "* )");
            self.line(format!("let {} = {} (* {} *)", name, i, disp));
        }
        self.line("");
    }

    fn payload_ty(&self, p: &Payload) -> String {
        match p {
            Payload::None => String::new(),
            Payload::Tuple(ts) => {
                let parts: Vec<String> = ts
                    .iter()
                    .map(|t| match t {
                        Ty::Tuple(_) => format!("({})", self.n.ml(t)),
                        _ => self.n.ml_atom(t),
                    })
                    .collect();
                format!(" of {}", parts.join(" * "))
            }
            Payload::Record(fs) => {
                let parts: Vec<String> = fs.iter().zip(Names::ctor_fields(fs)).map(|(f, name)| format!("{} : {}", name, self.n.ml(&f.ty))).collect();
                format!(" of {{ {} }}", parts.join("; "))
            }
        }
    }

    fn types(&mut self) {
        let c = self.c;
        let mut defs: Vec<String> = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = self.n.ty[i].clone();
            match self.n.kind(id) {
                Kind::Enum => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let ctors: Vec<String> = (0..cs.len()).map(|k| self.n.ctor[&(id, k)].clone()).collect();
                    defs.push(format!("(* The enum [{}] *)\n{} = {}", d.name, name, ctors.join(" | ")));
                }
                Kind::Variant => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let kind = &self.n.kind_ty[i];
                    defs.push(format!("(* The variant type [{}]: a constructor and its location *)\n{} = {} node", d.name, name, kind));
                    let mut s = format!("{} =", kind);
                    for (k, ct) in cs.iter().enumerate() {
                        let _ = write!(s, "\n  | {}{}", self.n.ctor[&(id, k)], self.payload_ty(&ct.payload));
                    }
                    defs.push(s);
                }
                Kind::Record => {
                    let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                    let parts: Vec<String> =
                        Names::record_fields(c, id).iter().zip(fs).map(|(f, fd)| format!("  {} : {};", f, self.n.ml(&fd.ty))).collect();
                    defs.push(format!("(* The record type [{}] *)\n{} = {{\n{}\n}}", d.name, name, parts.join("\n")));
                }
                Kind::SyntaxError | Kind::Pending => {}
            }
        }
        for (i, d) in defs.iter().enumerate() {
            self.line(format!("{} {}", if i == 0 { "type" } else { "and" }, d));
            self.line("");
        }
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
        for (x, name) in c.externs.iter().zip(self.n.public.externs.clone()) {
            let ps: Vec<String> = if x.params.is_empty() { vec!["unit".into()] } else { x.params.iter().map(|t| self.n.ml_atom(t)).collect() };
            self.line(format!("  {} : {} -> {};", name, ps.join(" -> "), self.n.ml_atom(&x.ret)));
        }
        self.line("}");
        self.line("");
    }

    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        let public = self.n.public.feature.clone();
        for ((f, t), x) in c.features.iter().zip(self.n.feature_ty.clone()).zip(&public) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("(** Values of feature [{}], in order. *)", f.name));
            self.line(format!("type {} = [ {} ]", t, x.values.join(" | ")));
            self.line("");
        }
        self.line("(** Which grammar the parser accepts: the spec's [feature] declarations. *)");
        self.line("type features = {");
        for ((f, t), x) in c.features.iter().zip(self.n.feature_ty.clone()).zip(&public) {
            self.line(format!("  {} : {};", x.field, if f.is_bool() { "bool".to_string() } else { t }));
        }
        self.line("}");
        self.line("");
        let defaults: Vec<String> = c
            .features
            .iter()
            .zip(&public)
            .map(|(f, x)| format!("{} = {}", x.field, if f.is_bool() { "false" } else { &x.values[0] }))
            .collect();
        self.line("(** Every feature off or at its first value. *)");
        self.line(format!("let default_features : features = {{ {} }}", defaults.join("; ")));
        self.line("");
        let strides = crate::backend::feature_strides(c);
        let terms: Vec<String> = c
            .features
            .iter()
            .zip(&public)
            .zip(&strides)
            .map(|((f, x), s)| {
                let fv = format!("f.{}", x.field);
                let idx = if f.is_bool() {
                    format!("(if {} then 1 else 0)", fv)
                } else {
                    let arms: Vec<String> = x.values.iter().enumerate().map(|(i, v)| format!("{} -> {}", v, i)).collect();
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
        let dn = self.n.ty[dt.0 as usize].clone();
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
            let ct = c.types.ctor(dt, d.ctor);
            let pat = if matches!(ct.payload, Payload::None) { "" } else { " _" };
            self.line(format!("  | {}{} -> {}", self.n.ctor[&(dt, d.ctor)], pat, i));
        }
        self.line("");
        self.line("(** A diagnostic's entry in [diagnostics]. *)");
        self.line(format!("let diagnostic_info (d : {}) : diagnostic_info = diagnostics.(diagnostic_index d)", dn));
        self.line("");
        self.line("(** The level each diagnostic is reported at; [None] keeps the level the check function");
        self.line("    reports it at, and [Some Level.None] drops it. *)");
        self.line("type levels = {");
        let fields = self.n.public.level_fields.clone();
        for f in &fields {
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
        for (d, f) in c.diagnostics.iter().zip(&fields) {
            let mut pats = vec![ml_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| ml_str(x)));
            self.line(format!("  | {} -> Some {{ l with {} = Some level }}", pats.join(" | "), f));
        }
        self.line("  | _ -> None");
        self.line("");
    }

    /// The spec's `fn` declarations (`ty_fn_<name>`), one recursive group. They take the location
    /// of the rule being reduced (where their errors are reported) and the externs before their
    /// own parameters, and the collector of the reports if they report.
    fn funs(&mut self) {
        let mut first = true;
        for fd in &self.c.funs {
            let mut f = Fx::new(self.c, self.n);
            let mut params = Vec::new();
            for (p, t) in &fd.params {
                let v = f.fresh(p);
                params.push(format!(" ({} : {})", v, self.n.ml(t)));
                f.scope.push((p.clone(), v));
            }
            let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc_".into() };
            let body = f.expr(&fd.body, &cx);
            let rp = if fd.reports { format!(" (r_ : {} ty_reporter)", self.n.diag) } else { String::new() };
            let _ = writeln!(
                self.out,
                "{} ty_fn_{} (loc_ : loc) (x_ : externs){}{} : {} =\n  {}\n",
                if first { "let rec" } else { "and" },
                fd.name,
                rp,
                params.concat(),
                self.n.ml(&fd.ret),
                body
            );
            first = false;
        }
    }

    /// The reports of the check function `f` on `v`, with `levels` and `externs` in scope
    fn run_check(&self, f: usize, v: &str) -> String {
        let level_of = if self.c.diagnostic_type.is_some() { "(fun d -> levels_get levels (diagnostic_index d))" } else { "(fun () -> None)" };
        format!("ty_run_check {} (fun r_ -> ty_fn_{} no_loc externs r_ {})", level_of, self.c.funs[f].name, v)
    }

    fn actions_and_tables(&mut self) {
        self.funs();
        let mut fns = Vec::new();
        for p in 0..self.g.prods.len() {
            fns.push(self.production_fn(p));
        }
        let g = self.g;
        self.line("let ty_prod_fn : ty_action array = [|");
        for (p, f) in fns.iter().enumerate() {
            self.line(format!("  {}; (* {} *)", f, g.show_prod(p, None).replace("*)", "* )").replace("(*", "( *")));
        }
        self.line("|]");
        self.line(format!("let ty_prod_lhs = ty_unpack {}", pack(g.prods.iter().map(|p| p.lhs as i64))));
        self.line(format!("let ty_prod_len = ty_unpack {}", pack(g.prods.iter().map(|p| p.rhs.len() as i64))));
        let names: Vec<String> = (0..g.terminals.len()).map(|i| if i == 0 { "end of input".to_string() } else { g.terminals[i].name.clone() }).collect();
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
        let (terms, nts) = crate::backend::repair_tables(self.c, self.g);
        self.line(format!("let ty_repair_terms = ty_unpack {}", pack(terms)));
        let flat: Vec<i64> = nts.iter().flat_map(|&(n, p)| [n as i64, p as i64]).collect();
        self.line(format!("let ty_repair_nts = (let a = ty_unpack {} in Array.init (Array.length a / 2) (fun i -> (a.(2 * i), a.(2 * i + 1))))", pack(flat)));
        self.line("");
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
            let mut extra = Vec::new();
            for ((s, k), codes) in crate::backend::glr_extra(self.c, t) {
                extra.extend([codes.len() as i64 + 2, s as i64, k as i64]);
                extra.extend(codes);
            }
            let _ = writeln!(configs, "  extra = ty_extra (Array.length ty_term_names) {};", pack(extra));
            let _ = writeln!(configs, "  strings = ty_pool;");
            for f in [
                "act_cells", "goto_cells", "kernel_off", "kernel_items", "err_expects", "err_ctx", "err_bracket", "cats", "cat_names",
                "prod_lhs", "prod_len", "prod_fn", "term_names", "prefer", "nt_names", "prod_lhs_names", "prod_rhs_names", "repair_terms", "repair_nts",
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
        -(self.g.prods.len() as i64) - 2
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
            let checked = !["TyActBase", "TyActDefault", "TyGotoBase", "TyLexClass", "TyLexTrans", "TyLexAccept"].contains(&name);
            let _ = writeln!(o, "let {} (s : string) (i : int) : int = {}", super::snake_case(name), read(bits, checked, "i", self.offset(name) as i64));
        }
        for cells in self.cells() {
            o.push_str(&cells.readers());
        }
        let _ = writeln!(o, "let ty_act_default_code = {}", self.default_code());
        o
    }

    /// Emit the action function for a production and return the expression to put in the table.
    fn production_fn(&mut self, p: usize) -> String {
        let pr = &self.g.prods[p];
        match &pr.action {
            ProdAction::Accept => "ty_m_unit".into(),
            ProdAction::BuilderNil | ProdAction::ListEmpty => "ty_m_empty".into(),
            ProdAction::OptNone => "ty_m_none".into(),
            ProdAction::OptSome => "ty_m_some".into(),
            ProdAction::Identity => "ty_m_first".into(),
            ProdAction::ListFreeze => "ty_m_freeze".into(),
            ProdAction::BuilderSingle => "ty_m_single".into(),
            ProdAction::BuilderCons { list, elem } => format!("(ty_m_cons {} {})", list, elem),
            ProdAction::User(ua) => {
                let name = format!("ty_a{}", p);
                let rule = &self.c.rules[ua.rule];
                let mut f = Fx::new(self.c, self.n);
                let mut pre = String::new();
                let r = f.user_action(ua, "loc_".into(), &mut pre);
                let _ = writeln!(self.out, "(* {} *)", self.g.show_prod(p, None).replace("*)", "* )").replace("(*", "( *"));
                let _ = writeln!(self.out, "let {} : ty_action = fun v_ l_ b_ loc_ x_ ->", name);
                self.out.push_str(&pre);
                let _ = writeln!(self.out, "  Obj.repr ({} : {})", r, self.n.ml(&rule.ty));
                self.line("");
                name
            }
        }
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
        let start = |s: &usize| {
            format!("{{ byte_class = ty_shared_lex_class; num_classes = {}; trans = ty_shared_lex_trans; accept = ty_shared_lex_accept; start_state = {} }}", l.num_classes, s)
        };
        let all: Vec<String> = l.starts.iter().map(start).collect();
        let _ = writeln!(o, "let ty_all_lexers : ty_lex_tables array = [|\n  {};\n|]", all.join(";\n  "));
        self.out.push_str(&o);
        if c.tokens_vary {
            self.line(format!("let ty_lex_by_config = ty_unpack {}", pack(c.lexer_by_config.iter().map(|&i| i as i64))));
            self.line("let ty_lexer_of (f : features) : ty_lex_tables = ty_all_lexers.(ty_lex_by_config.(ty_config f))");
        }
        self.line("");
    }

    fn convert_fn(&mut self) {
        self.line("let ty_convert (kind : int) (s : string) (l : loc) (x : externs) : Obj.t =");
        self.line("  match kind with");
        for (k, tok) in self.c.tokens.iter().enumerate() {
            let body = match tok.convert {
                None => continue,
                Some(Convert::Identity) => "Obj.repr s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "Obj.repr (ty_int_of_string s l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "Obj.repr (ty_float_of_string s l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Extern(i)) => format!(
                    "Obj.repr (try x.{} s with Action_error m -> Stdlib.raise (Ty_error (m, l)))",
                    self.n.public.externs[i]
                ),
            };
            self.line(format!("  | {} -> {} (* {} *)", k + FIRST_TOKEN, body, tok.display().replace("*)", "* )").replace("(*", "( *")));
        }
        self.line("  | _ -> ty_unit");
        self.line("");
    }

    fn sexp(&mut self) {
        let c = self.c;
        let mut defs = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            let name = self.n.ty[i].clone();
            let body = match self.n.kind(id) {
                Kind::Enum => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let arms: Vec<String> = cs.iter().enumerate().map(|(k, ct)| format!("{} -> {}", self.n.ctor[&(id, k)], ml_str(&ct.name))).collect();
                    format!("match v with {}", arms.join(" | "))
                }
                Kind::Variant => {
                    let TypeKind::Variant(cs) = &d.kind else { unreachable!() };
                    let mut arms = Vec::new();
                    for (k, ct) in cs.iter().enumerate() {
                        let cn = &self.n.ctor[&(id, k)];
                        let (pat, parts) = match &ct.payload {
                            Payload::None => (cn.clone(), vec![]),
                            Payload::Tuple(ts) => {
                                let vs: Vec<String> = (0..ts.len()).map(|j| format!("f{}", j)).collect();
                                let parts = ts.iter().zip(&vs).map(|(t, v)| format!("{} {}", self.n.sexp_fn(t), v)).collect();
                                (format!("{} ({})", cn, vs.join(", ")), parts)
                            }
                            Payload::Record(fs) => {
                                let binds: Vec<String> = Names::ctor_fields(fs).iter().enumerate().map(|(j, f)| format!("{} = f{}", f, j)).collect();
                                let parts = fs.iter().enumerate().map(|(j, f)| format!("\":{} \" ^ {} f{}", f.name, self.n.sexp_fn(&f.ty), j)).collect();
                                (format!("{} {{ {} }}", cn, binds.join("; ")), parts)
                            }
                        };
                        arms.push(format!("\n  | {} -> ty_sexp_node {} [{}]", pat, ml_str(&ct.name), parts.join("; ")));
                    }
                    format!("match v.kind with{}", arms.concat())
                }
                Kind::Record => {
                    let TypeKind::Record(fs) = &d.kind else { unreachable!() };
                    let parts: Vec<String> = Names::record_fields(c, id)
                        .iter()
                        .zip(fs)
                        .map(|(f, fd)| format!("\":{} \" ^ {} v.{}", fd.name, self.n.sexp_fn(&fd.ty), f))
                        .collect();
                    format!("ty_sexp_record {} [{}]", ml_str(&d.name), parts.join("; "))
                }
                Kind::SyntaxError | Kind::Pending => continue,
            };
            defs.push(format!("sexp_{} (v : {}) : string =\n  {}", name, name, body));
        }
        if !defs.is_empty() {
            self.line("(** The canonical S-expression of a value (identical in every target language; locations of");
            self.line("    constructors are left out). *)");
        }
        for (i, d) in defs.iter().enumerate() {
            self.line(format!("{} {}", if i == 0 { "let rec" } else { "and" }, d));
            self.line("");
        }
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let multi = !c.features.is_empty();
        let diags = c.diagnostic_type.is_some();
        // Optional and labeled parameters, as declared and as passed on
        let mut params = String::new();
        let mut pass = String::new();
        if multi {
            params.push_str(" ?(features = default_features)");
            pass.push_str(" ~features");
        }
        if diags {
            params.push_str(" ?(levels = default_levels)");
            pass.push_str(" ~levels");
        }
        let mut limit = "";
        if c.glr {
            params.push_str(" ?(glr_limit = ty_glr_limit)");
            pass.push_str(" ~glr_limit");
            limit = "glr_limit ";
        }
        let (xparam, xpass, xval) = if has_ext { (" ~(externs : externs)", " ~externs", "externs") } else { ("", "", "()") };
        let tables = if multi { "(ty_tables_of features)" } else { "ty_tables_0" };
        let lex = if c.tokens_vary { "(ty_lexer_of features)" } else { "ty_all_lexers.(0)" };
        let d = self.n.diag.clone();
        if !c.lexers.is_empty() {
            let fp = if c.tokens_vary { " ?(features = default_features)" } else { "" };
            self.line("(** Split the input into tokens. The last token is EOF; lexical errors become ERROR tokens. *)");
            self.line(format!("let tokenize{}{} (text : string) : token list =", fp, xparam));
            self.line(format!("  Array.to_list (ty_lex {} ty_convert text {})", lex, xval));
            self.line("");
        }
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.n.ml(&r.ty);
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.n.public.starts[k].base;
            let (run, run_recover) = if c.glr { ("ty_glr_run", "ty_glr_run_recover") } else { ("ty_run", "ty_run_recover") };
            // `levels` and `externs` are in scope in the check
            let ext_let = if has_ext { "" } else { "  let externs = () in\n" };
            self.line(format!("let ty_parse_{}{}{} (toks : token array) : {} =", base, params, xparam, ret));
            self.out.push_str(ext_let);
            self.line(format!("  let v : {} = Obj.obj ({} {} {} toks {}{}) in", ret, run, tables, state, limit, xval));
            if let Some(f) = r.check {
                // `#[check(f)]`: the first error-level report fails the parse
                self.line(format!("  (match List.find_opt (fun (r : {} report) -> r.level = Level.Error) ({}) with", d, self.run_check(f, "v")));
                self.line("   | Some r -> Stdlib.raise (Parse_error (ty_error_of r.message r.loc))");
                self.line("   | None -> ());");
            }
            self.line("  v");
            self.line("");
            self.line(format!("let ty_try_parse_{}{}{} (toks : token array) : ({}, {}) parse_result =", base, params, xparam, ret, d));
            self.out.push_str(ext_let);
            self.line(format!("  let v, errors, accepted = {} {} {} toks {}{} in", run_recover, tables, state, limit, xval));
            self.line(format!("  let value : {} option = Option.map Obj.obj v in", ret));
            match r.check {
                Some(f) => self.line(format!("  let diagnostics = match value with Some v -> {} | None -> [] in", self.run_check(f, "v"))),
                None => self.line("  let diagnostics = [] in"),
            }
            self.line("  { value; errors; accepted; diagnostics }");
            self.line("");
            if !c.lexers.is_empty() {
                self.line(format!("(** Parse the whole input as [{}]. Raises [Parse_error] at the first error. *)", r.name));
                self.line(format!("let parse_{}{}{} (text : string) : {} =", base, params, xparam, ret));
                self.line(format!("  ty_parse_{}{}{} (ty_lex {} ty_convert text {})", base, pass, xpass, lex, xval));
                self.line("");
                self.line(format!("(** Parse the whole input as [{}] with error recovery. *)", r.name));
                self.line(format!("let try_parse_{}{}{} (text : string) : ({}, {}) parse_result =", base, params, xparam, ret, d));
                self.line(format!("  ty_try_parse_{}{}{} (ty_lex {} ty_convert text {})", base, pass, xpass, lex, xval));
                self.line("");
            }
            self.line("(** Parse a token sequence produced by an external lexer; it must end with EOF (kind 0).");
            self.line("    Raises [Parse_error] at the first error. *)");
            self.line(format!("let parse_{}_tokens{}{} (tokens : token list) : {} =", base, params, xparam, ret));
            self.line(format!("  ty_parse_{}{}{} (Array.of_list tokens)", base, pass, xpass));
            self.line("");
            self.line("(** Parse a token sequence with error recovery. ERROR tokens are reported as errors. *)");
            self.line(format!("let try_parse_{}_tokens{}{} (tokens : token list) : ({}, {}) parse_result =", base, params, xparam, ret, d));
            self.line(format!("  ty_try_parse_{}{}{} (Array.of_list tokens)", base, pass, xpass));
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
            let top = match &r.ty {
                Ty::Option(x) => format!("ty_sexp_option_top {} v", self.n.sexp_fn(x)),
                t => format!("{} v", self.n.sexp_fn(t)),
            };
            self.line(format!("let to_sexp_{} (v : {}) : string = {}", base, ret, top));
            self.line("");
            if c.glr {
                continue;
            }
            let fp = if multi { " ?(features = default_features)" } else { "" };
            self.line("(** Entry point of the checkpoint API. *)");
            self.line(format!("let start_{}{}{} () : {} checkpoint =", base, fp, xparam, ret));
            self.line(format!("  ty_start {} {} {}", tables, state, xval));
            self.line("");
        }
    }
}

// ---------------- Action bodies ----------------

/// Action context: slot values and locations, and `$loc`.
struct Ctx {
    slots: Vec<String>,
    slot_locs: Vec<String>,
    loc: String,
}

/// An integer operator on OCaml's `int`: exact, or the action error "integer overflow" (the
/// checked ones are runtime functions)
fn native_binop(op: BinOp, x: &str, y: &str, loc: &str) -> String {
    let f = match op {
        BinOp::Add => "ty_int_add",
        BinOp::Sub => "ty_int_sub",
        BinOp::Mul => "ty_int_mul",
        BinOp::Div => "ty_int_div",
        BinOp::Rem => "ty_int_rem",
        BinOp::Shl => "ty_int_shl",
        BinOp::Shr => "ty_int_shr",
        BinOp::BitAnd => return format!("{} land {}", x, y),
        BinOp::BitOr => return format!("{} lor {}", x, y),
        BinOp::BitXor => return format!("{} lxor {}", x, y),
        BinOp::Lt => return format!("({} : int) < {}", x, y),
        BinOp::Le => return format!("({} : int) <= {}", x, y),
        BinOp::Gt => return format!("({} : int) > {}", x, y),
        BinOp::Ge => return format!("({} : int) >= {}", x, y),
        BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or => unreachable!(),
    };
    format!("{} {} {} {}", f, x, y, loc)
}

/// Whether evaluating `e` may fail or report (so it must be evaluated in source order). With
/// OCaml's `int`, `+ - *`, unary `-` and big literals can fail too.
fn effectful(e: &TExpr, int64: bool) -> bool {
    let here = match &e.kind {
        TExprKind::Fail(_) => true,
        TExprKind::Binary(BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr, _, _) => true,
        TExprKind::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, _, _) | TExprKind::Unary(UnOp::Neg, _) => !int64,
        TExprKind::Int(v) => !int64 && !fits_int(*v),
        TExprKind::Call(callee, _) => !matches!(
            callee,
            Callee::Builtin(b) if !matches!(b, Builtin::IntOfString | Builtin::FloatOfString)
        ),
        _ => false,
    };
    here || e.children().into_iter().any(|c| effectful(c, int64))
}

struct Fx<'a> {
    c: &'a Checked,
    n: &'a Names,
    used: HashSet<String>,
    scope: Vec<(String, String)>,
}

impl<'a> Fx<'a> {
    fn new(c: &'a Checked, n: &'a Names) -> Self {
        let used: HashSet<String> = ["v_", "l_", "b_", "loc_", "x_", "r_", "v", "externs", "levels"].iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        Fx { c, n, used, scope: vec![] }
    }

    fn fresh(&mut self, base: &str) -> String {
        let mut base = ident_ok(&snake_case(base)).to_ascii_lowercase();
        if base.starts_with("ty_") || base.starts_with('_') {
            base = format!("u{}", base);
        }
        let mut cand = base.clone();
        let mut k = 2;
        while self.used.contains(&cand) {
            cand = format!("{}_{}", base, k);
            k += 1;
        }
        self.used.insert(cand.clone());
        cand
    }

    fn lookup(&self, user: &str) -> String {
        self.scope.iter().rev().find(|(u, _)| u == user).map(|(_, p)| p.clone()).expect("unbound local after type checking")
    }

    /// The action of an alternative: `let` bindings for the slots go to `pre`; returns the value
    fn user_action(&mut self, ua: &UserAction, loc: String, pre: &mut String) -> String {
        let alt = &self.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        let mut slot_locs = Vec::new();
        for (i, src) in ua.slots.iter().enumerate() {
            let item = &alt.items[i];
            let t = self.n.ml(&item.ty);
            match src {
                SlotSrc::Rhs(j) => {
                    let v = self.fresh(item.binder.as_deref().unwrap_or("slot"));
                    let _ = writeln!(pre, "  let {} : {} = Obj.obj v_.(b_ + {}) in", v, t, j);
                    slots.push(v);
                    slot_locs.push(format!("l_.(b_ + {})", j));
                }
                SlotSrc::Inline(inner) => {
                    let lv = self.fresh("loc");
                    let _ = writeln!(pre, "  let {} = ty_range_loc l_ b_ {} {} loc_ in", lv, inner.range.0, inner.range.1);
                    let r = self.user_action(inner, lv.clone(), pre);
                    let v = self.fresh(item.binder.as_deref().unwrap_or("inl"));
                    let _ = writeln!(pre, "  let {} : {} = {} in", v, t, r);
                    slots.push(v);
                    slot_locs.push(lv);
                }
            }
        }
        let cx = Ctx { slots, slot_locs, loc };
        self.expr(&alt.action, &cx)
    }

    /// The operands `es`, evaluated in source order: those that may fail or report are bound
    /// with `let` (in the returned prefix) when more than one does; the others stay in place.
    fn args(&mut self, es: &[TExpr], cx: &Ctx) -> (String, Vec<String>) {
        let order = es.iter().filter(|e| effectful(e, self.n.int64)).count() > 1;
        let mut pre = String::new();
        let mut out = Vec::new();
        for e in es {
            let v = self.expr(e, cx);
            if order && effectful(e, self.n.int64) {
                let t = self.fresh("a");
                let _ = write!(pre, "let {} = {} in ", t, v);
                out.push(t);
            } else {
                out.push(v);
            }
        }
        (pre, out)
    }

    /// An OCaml expression (parenthesized unless atomic) for `e`.
    fn expr(&mut self, e: &TExpr, cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => cx.slots[*i].clone(),
            TExprKind::Var(VarRef::Local(x)) => self.lookup(x),
            TExprKind::Int(v) if n.int64 => ml_int(*v),
            TExprKind::Int(v) if fits_int(*v) => ml_native_int(*v),
            // A literal beyond 63 bits (there are no negative literals): its value does not fit
            TExprKind::Int(_) => format!("(ty_overflow {})", cx.loc),
            TExprKind::Float(f) => ml_float(*f),
            TExprKind::Str(s) => ml_str(s),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Unit => "()".into(),
            TExprKind::Ctor { ty, ctor, args } => {
                let cn = &n.ctor[&(*ty, *ctor)];
                if c.types.get(*ty).is_enum() {
                    return cn.clone();
                }
                let (pre, vals) = self.args(args, cx);
                let k = match &c.types.ctor(*ty, *ctor).payload {
                    Payload::None => cn.clone(),
                    Payload::Tuple(_) => format!("{} ({})", cn, vals.join(", ")),
                    Payload::Record(fs) => {
                        let parts: Vec<String> = Names::ctor_fields(fs).iter().zip(&vals).map(|(f, v)| format!("{} = {}", f, v)).collect();
                        format!("{} {{ {} }}", cn, parts.join("; "))
                    }
                };
                format!("({}({{ kind = {}; loc = {} }} : {}))", pre, k, cx.loc, n.ty[ty.0 as usize])
            }
            TExprKind::Record { ty, fields } => {
                let names = Names::record_fields(c, *ty);
                let (pre, vals) = self.args(fields, cx);
                let parts: Vec<String> = names.iter().zip(&vals).map(|(f, v)| format!("{} = {}", f, v)).collect();
                format!("({}({{ {} }} : {}))", pre, parts.join("; "), n.ty[ty.0 as usize])
            }
            TExprKind::Field { expr, ty, field } => {
                let v = self.expr(expr, cx);
                let f = &Names::record_fields(c, *ty)[*field];
                format!("(({} : {}).{})", v, n.ty[ty.0 as usize], f)
            }
            TExprKind::Tuple(es) => {
                let (pre, vals) = self.args(es, cx);
                format!("({}({}))", pre, vals.join(", "))
            }
            TExprKind::List(es) => {
                let (pre, vals) = self.args(es, cx);
                format!("({}[{}])", pre, vals.join("; "))
            }
            TExprKind::Cons(h, t) => {
                let (pre, v) = self.args(&[(**h).clone(), (**t).clone()], cx);
                format!("({}({} :: {}))", pre, v[0], v[1])
            }
            TExprKind::Append(a, b) => {
                let (pre, v) = self.args(&[(**a).clone(), (**b).clone()], cx);
                if matches!(e.ty, Ty::String) {
                    format!("({}({} ^ {}))", pre, v[0], v[1])
                } else {
                    format!("({}(ty_append {} {}))", pre, v[0], v[1])
                }
            }
            TExprKind::None => "None".into(),
            TExprKind::Some(x) => format!("(Some {})", self.expr(x, cx)),
            TExprKind::Call(callee, args) => self.call(callee, args, cx),
            TExprKind::Let(p, e1, e2) => {
                let v = self.expr(e1, cx);
                let depth = self.scope.len();
                let pat = self.pat(p, &e1.ty);
                let r = self.expr(e2, cx);
                self.scope.truncate(depth);
                format!("(let ({} : {}) = {} in\n    {})", pat, n.ml(&e1.ty), v, r)
            }
            TExprKind::If(cond, t, f) => {
                let cv = self.expr(cond, cx);
                let tv = self.expr(t, cx);
                let fv = self.expr(f, cx);
                format!("(if {} then {} else {})", cv, tv, fv)
            }
            TExprKind::Match(scrut, arms) => {
                let sv = self.expr(scrut, cx);
                let mut out = format!("(match ({} : {}) with", sv, n.ml(&scrut.ty));
                for TArm { pat: p, guard, body, .. } in arms {
                    if !n.int64 && has_wide_int(p) {
                        // No OCaml int equals the literal: the arm never matches
                        continue;
                    }
                    let depth = self.scope.len();
                    let pat = self.pat(p, &scrut.ty);
                    let g = guard.as_ref().map(|g| format!(" when {}", self.expr(g, cx))).unwrap_or_default();
                    let v = self.expr(body, cx);
                    self.scope.truncate(depth);
                    let _ = write!(out, "\n    | {}{} -> {}", pat, g, v);
                }
                out.push(')');
                out
            }
            TExprKind::Binary(op, a, b) => match op {
                BinOp::And | BinOp::Or => {
                    let av = self.expr(a, cx);
                    let bv = self.expr(b, cx);
                    format!("({} {} {})", av, if *op == BinOp::And { "&&" } else { "||" }, bv)
                }
                BinOp::Eq | BinOp::Ne => {
                    let (pre, v) = self.args(&[(**a).clone(), (**b).clone()], cx);
                    format!("({}({} : {}) {} {})", pre, v[0], n.ml(&a.ty), if *op == BinOp::Eq { "=" } else { "<>" }, v[1])
                }
                // The integer operators (DESIGN §3.5). With `int64`: wrapping, inline, and the
                // ones that can fail are runtime functions that raise `Ty_error` at the action's
                // location; with `int`: `native_binop`
                _ => {
                    let (pre, v) = self.args(&[(**a).clone(), (**b).clone()], cx);
                    let (x, y) = (&v[0], &v[1]);
                    let e = match op {
                        _ if !n.int64 => native_binop(*op, x, y, &cx.loc),
                        BinOp::Add => format!("Int64.add {} {}", x, y),
                        BinOp::Sub => format!("Int64.sub {} {}", x, y),
                        BinOp::Mul => format!("Int64.mul {} {}", x, y),
                        BinOp::Div => format!("ty_int_div {} {} {}", x, y, cx.loc),
                        BinOp::Rem => format!("ty_int_rem {} {} {}", x, y, cx.loc),
                        BinOp::Shl => format!("ty_int_shl {} {} {}", x, y, cx.loc),
                        BinOp::Shr => format!("ty_int_shr {} {} {}", x, y, cx.loc),
                        BinOp::BitAnd => format!("Int64.logand {} {}", x, y),
                        BinOp::BitOr => format!("Int64.logor {} {}", x, y),
                        BinOp::BitXor => format!("Int64.logxor {} {}", x, y),
                        BinOp::Lt => format!("Int64.compare {} {} < 0", x, y),
                        BinOp::Le => format!("Int64.compare {} {} <= 0", x, y),
                        BinOp::Gt => format!("Int64.compare {} {} > 0", x, y),
                        BinOp::Ge => format!("Int64.compare {} {} >= 0", x, y),
                        BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or => unreachable!(),
                    };
                    format!("({}{})", pre, e)
                }
            },
            TExprKind::Not(a) => format!("(Stdlib.not {})", self.expr(a, cx)),
            TExprKind::Unary(UnOp::Neg, a) if n.int64 => format!("(Int64.neg {})", self.expr(a, cx)),
            TExprKind::Unary(UnOp::BitNot, a) if n.int64 => format!("(Int64.lognot {})", self.expr(a, cx)),
            TExprKind::Unary(UnOp::Neg, a) => format!("(ty_int_neg {} {})", self.expr(a, cx), cx.loc),
            TExprKind::Unary(UnOp::BitNot, a) => format!("(lnot {})", self.expr(a, cx)),
            TExprKind::Fail(msg) => {
                let m = self.expr(msg, cx);
                format!("(Stdlib.raise (Ty_error ({}, {})))", m, cx.loc)
            }
            TExprKind::Loc(None) => cx.loc.clone(),
            TExprKind::Loc(Some(i)) => cx.slot_locs[*i].clone(),
        }
    }

    /// A call of a built-in, an extern, a function or a report operation. Built-ins and operators
    /// are generated here: new ones go into the `match` below.
    fn call(&mut self, callee: &Callee, args: &[TExpr], cx: &Ctx) -> String {
        let c = self.c;
        let n = self.n;
        if let Callee::Report(l) = callee {
            // The diagnostic first; the message and the location only if the report is kept
            let d = self.expr(&args[0], cx);
            let (dv, lv) = (self.fresh("d"), self.fresh("lv"));
            let (mv, locv) = (self.fresh("msg"), self.fresh("at"));
            let m = self.expr(&args[1], cx);
            let at = self.expr(&args[2], cx);
            return format!(
                "(let {dv} = {d} in let {lv} = ty_report_level r_ Level.{lvl} {dv} in\n    if {lv} <> Level.None then (let {mv} = {m} in let {locv} = {at} in ty_report_add r_ {lv} {dv} {mv} {locv}))",
                lvl = camel_case(l.name())
            );
        }
        let (pre, a) = self.args(args, cx);
        let call = match callee {
            Callee::Builtin(b) => match b {
                Builtin::IntOfString => format!("ty_int_of_string {} {}", a[0], cx.loc),
                Builtin::FloatOfString => format!("ty_float_of_string {} {}", a[0], cx.loc),
                Builtin::MapEmpty => "Pmap.empty".to_string(),
                Builtin::MapGet => format!("Pmap.find_opt {} {}", a[1], a[0]),
                Builtin::MapSet => format!("Pmap.add {} {} {}", a[1], a[2], a[0]),
                Builtin::MapRemove => format!("Pmap.remove {} {}", a[1], a[0]),
                Builtin::StringOfInt => format!("{} {}", if n.int64 { "Int64.to_string" } else { "string_of_int" }, a[0]),
                Builtin::StringConcat => format!("String.concat \"\" {}", a[0]),
                Builtin::ListRev => format!("List.rev {}", a[0]),
                Builtin::ListLength if n.int64 => format!("Int64.of_int (List.length {})", a[0]),
                Builtin::ListLength => format!("List.length {}", a[0]),
                Builtin::Trace => format!("Fun.id {}", a[0]),
                // A constructor's own `loc: loc` field is its location: `loc_of` reads it and
                // `at` replaces it too, as in the other targets
                Builtin::LocOf => match &args[0].ty {
                    Ty::Named(id) => {
                        let (own, all) = own_loc_ctors(c, n, *id);
                        if own.is_empty() {
                            format!("({} : {}).loc", a[0], n.ty[id.0 as usize])
                        } else {
                            let v = self.fresh("v");
                            let arms: String = own.iter().map(|k| format!(" | {} {{ loc = l_; _ }} -> l_", k)).collect();
                            let rest = if all { String::new() } else { format!(" | _ -> {}.loc", v) };
                            format!("(let {} : {} = {} in match {}.kind with{}{})", v, n.ty[id.0 as usize], a[0], v, arms, rest)
                        }
                    }
                    _ => unreachable!("`loc_of` takes a variant"),
                },
                Builtin::At => match &args[1].ty {
                    Ty::Named(id) => {
                        let (own, all) = own_loc_ctors(c, n, *id);
                        if own.is_empty() {
                            format!("{{ ({} : {}) with loc = {} }}", a[1], n.ty[id.0 as usize], a[0])
                        } else {
                            let (v, l) = (self.fresh("v"), self.fresh("l"));
                            let arms: String = own.iter().map(|k| format!(" | {} r_ -> {} {{ r_ with loc = {} }}", k, k, l)).collect();
                            let rest = if all { String::new() } else { " | k_ -> k_".to_string() };
                            format!(
                                "(let {} : {} = {} in let {} = {} in {{ loc = {}; kind = (match {}.kind with{}{}) }})",
                                v, n.ty[id.0 as usize], a[1], l, a[0], l, v, arms, rest
                            )
                        }
                    }
                    _ => unreachable!("`at` takes a variant"),
                },
                Builtin::Chars => format!("ty_chars {}", a[0]),
                Builtin::CharCode => format!("ty_char_code {}", a[0]),
                Builtin::CharOf => format!("ty_char_of {}", a[0]),
            },
            Callee::Extern(i) => {
                // The arguments first, outside the handler
                let vs: Vec<String> = a.iter().map(|_| self.fresh("a")).collect();
                let binds: String = vs.iter().zip(&a).map(|(v, x)| format!("let {} = {} in ", v, x)).collect();
                let actual = if vs.is_empty() { "()".to_string() } else { vs.join(" ") };
                format!(
                    "{}(try x_.{} {} with Action_error m_ -> Stdlib.raise (Ty_error (m_, {})))",
                    binds,
                    self.n.public.externs[*i],
                    actual,
                    cx.loc
                )
            }
            Callee::Fun(i) => format!(
                "ty_fn_{} {} x_{}{}",
                c.funs[*i].name,
                cx.loc,
                if c.funs[*i].reports { " r_" } else { "" },
                a.iter().map(|x| format!(" {}", x)).collect::<String>()
            ),
            Callee::Op { .. } => unreachable!("refused by `unsupported`"),
            Callee::Report(_) => unreachable!(),
        };
        format!("({}{})", pre, call)
    }

    /// An OCaml pattern for `p` on a value of type `ty`; its variables go into the scope.
    fn pat(&mut self, p: &TPat, ty: &Ty) -> String {
        let c = self.c;
        let n = self.n;
        match p {
            TPat::Wild => "_".into(),
            TPat::Unit => "()".into(),
            TPat::Var(x) => {
                let v = self.fresh(x);
                self.scope.push((x.clone(), v.clone()));
                v
            }
            TPat::As(x, inner) => {
                let ip = self.pat(inner, ty);
                let v = self.fresh(x);
                self.scope.push((x.clone(), v.clone()));
                format!("({} as {})", ip, v)
            }
            TPat::Int(v) if n.int64 => ml_int_pat(*v),
            TPat::Int(v) => ml_native_int(*v),
            TPat::Str(s) => ml_str(s),
            TPat::Bool(b) => b.to_string(),
            TPat::Tuple(ps) => {
                let Ty::Tuple(ts) = ty else { unreachable!() };
                let parts: Vec<String> = ps.iter().zip(ts).map(|(p, t)| self.pat(p, t)).collect();
                format!("({})", parts.join(", "))
            }
            TPat::Ctor { ty: tid, ctor, args } => {
                let cn = n.ctor[&(*tid, *ctor)].clone();
                if c.types.get(*tid).is_enum() {
                    return cn;
                }
                let payload = &c.types.ctor(*tid, *ctor).payload;
                let tys = payload.tys();
                let k = if args.iter().all(|a| matches!(a, TPat::Wild)) {
                    if matches!(payload, Payload::None) {
                        cn
                    } else {
                        format!("{} _", cn)
                    }
                } else {
                    let ps: Vec<String> = args.iter().zip(&tys).map(|(p, t)| self.pat(p, t)).collect();
                    match payload {
                        Payload::Tuple(_) => format!("{} ({})", cn, ps.join(", ")),
                        Payload::Record(fs) => {
                            let parts: Vec<String> = Names::ctor_fields(fs).iter().zip(&ps).map(|(f, p)| format!("{} = {}", f, p)).collect();
                            format!("{} {{ {} }}", cn, parts.join("; "))
                        }
                        Payload::None => unreachable!(),
                    }
                };
                format!("({{ kind = {}; _ }} : {})", k, n.ty[tid.0 as usize])
            }
            TPat::Record { ty: tid, fields } => {
                let names = Names::record_fields(c, *tid);
                let tys: Vec<Ty> = c.types.record_fields(*tid).unwrap().iter().map(|f| f.ty.clone()).collect();
                let parts: Vec<String> = fields.iter().zip(&names).zip(&tys).map(|((p, f), t)| format!("{} = {}", f, self.pat(p, t))).collect();
                format!("({{ {} }} : {})", parts.join("; "), n.ty[tid.0 as usize])
            }
            TPat::Nil => "[]".into(),
            TPat::Cons(h, tl) => {
                let Ty::List(et) = ty else { unreachable!() };
                let hp = self.pat(h, et);
                let tp = self.pat(tl, ty);
                format!("({} :: {})", hp, tp)
            }
            TPat::None => "None".into(),
            TPat::Some(inner) => {
                let Ty::Option(it) = ty else { unreachable!() };
                format!("(Some {})", self.pat(inner, it))
            }
        }
    }
}
