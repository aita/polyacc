//! Go backend: generates a single Go file (one package) with the types, lexer, parser tables,
//! runtime and the public API (`Parse<Start>`, `ParseOptions`, `Start<Start>`, `Tokenize`, `ToSexp`).

use super::layout::{self, LexLayout, Nums, ParseLayout};
use super::{camel_case, terminal_idents, OutputFile};
use crate::elab::types::Builtin;
use crate::elab::{Checked, Convert};
use crate::emit::Program;
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants};
use std::fmt::Write as _;
use types::Cx;

mod body;
mod host;
pub mod style;
mod types;

pub use body::POLICY;
pub use host::problems as host_problems;

const RUNTIME: &str = include_str!("runtime.go");
const STRINGS: &str = include_str!("strings.go");

pub(super) const KEYWORDS: &[&str] = &[
    "break", "case", "chan", "const", "continue", "default", "defer", "else", "fallthrough", "for", "func", "go", "goto", "if",
    "import", "interface", "map", "package", "range", "return", "select", "struct", "switch", "type", "var",
];

/// Predeclared identifiers, imported packages and the runtime's names.
const RESERVED: &[&str] = &[
    "any", "bool", "byte", "comparable", "complex64", "complex128", "error", "float32", "float64", "int", "int8", "int16", "int32",
    "int64", "rune", "string", "uint", "uint8", "uint16", "uint32", "uint64", "uintptr", "true", "false", "iota", "nil", "append",
    "cap", "clear", "close", "complex", "copy", "delete", "imag", "len", "make", "max", "min", "new", "panic", "print", "println",
    "real", "recover", "math", "sort", "strconv", "strings", "sync", "utf8", "Pos", "Loc", "StartPos", "NoLoc", "SyntaxError",
    "ParseError", "ParseOptions", "Token", "ActionError", "StackElement", "LrItem", "Env", "Checkpoint", "InputNeeded", "Shifting", "AboutToReduce",
    "HandlingError", "Accepted", "Rejected", "Externs", "Tokenize", "ToSexp", "v_", "l_", "loc_", "x_", "r_", "Level", "LevelDefault",
    "LevelNone", "LevelWarning", "LevelError", "DiagnosticInfo", "Report", "Diagnostics", "DiagnosticInfoOf", "Map", "NewStates", "Locales",
];

/// Every construct can be represented in Go.
pub fn unsupported(_c: &Checked, _g: &Grammar) -> Vec<String> {
    vec![]
}

pub fn generate(c: &Checked, g: &Grammar, v: &Variants) -> OutputFile {
    let mut p = Program::new(c, g, &style::GoStyle::new(c, g));
    let hosts = host::hosts(c, g);
    host::apply(&hosts, &mut p.names);
    hosts.publish(&mut p);
    let dialects = crate::grammar::dialects::dialects(c, g, v);
    let mut e = Emitter { x: &Cx { p: &p, hosts }, c, g, v, tables: layout::parse_layout(c, g, v), lex: (!c.lexers.is_empty()).then(|| layout::lex_layout(c, dialects.as_ref())), dialects, out: String::new() };
    e.emit_all();
    OutputFile { path: format!("{}.go", package(c)), contents: e.out }
}

/// The package
fn package(c: &Checked) -> String {
    c.output.package.clone().unwrap_or_else(|| package_name(&c.name))
}

pub fn package_name(grammar: &str) -> String {
    let s: String = grammar.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    if s.is_empty() || s.chars().next().unwrap().is_ascii_digit() || KEYWORDS.contains(&s.as_str()) {
        format!("p{}", s)
    } else {
        s
    }
}

pub fn go_str(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch {
            '\\' => o.push_str("\\\\"),
            '"' => o.push_str("\\\""),
            '\n' => o.push_str("\\n"),
            '\t' => o.push_str("\\t"),
            '\r' => o.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                let _ = write!(o, "\\x{:02x}", c as u32);
            }
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn go_float(f: f64) -> String {
    if f.is_nan() {
        return "math.NaN()".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "math.Inf(1)".into() } else { "math.Inf(-1)".into() };
    }
    let s = format!("{:?}", f);
    if s.contains('.') || s.contains('e') {
        s
    } else {
        format!("{}.0", s)
    }
}

// ---------------- Whole file ----------------

struct Emitter<'a> {
    /// If a parser tries other configurations after a syntax error
    dialects: Option<crate::grammar::dialects::Dialects>,
    x: &'a Cx<'a>,
    c: &'a Checked,
    g: &'a Grammar,
    v: &'a Variants,
    tables: ParseLayout,
    /// None if the spec has no lexer
    lex: Option<LexLayout>,
    out: String,
}

impl<'a> Emitter<'a> {
    fn line(&mut self, s: impl AsRef<str>) {
        self.out.push_str(s.as_ref());
        self.out.push('\n');
    }

    /// The number types of the tables, which the runtime uses
    fn table_types(&mut self) {
        let mut out = String::from("// Number types of the tables\ntype (\n");
        for (name, bits) in layout::number_types(&self.tables, self.lex.as_ref()) {
            if !name.starts_with("TyKernel") {
                let _ = writeln!(out, "\tty{} = uint{}", &name[2..], bits);
            }
        }
        let _ = writeln!(out, ")\n\nconst (\n\ttyActBits  = {}\n\ttyGotoBits = {}\n)\n", self.tables.act.bits, self.tables.goto.bits);
        self.out.push_str(&out);
    }

    /// `ty{name}{...}`: a slice of numbers
    fn nums(name: &str, t: &Nums) -> String {
        format!("[]ty{}{{{}}}", name, t.literals().join(", "))
    }

    fn emit_all(&mut self) {
        let c = self.c;
        // The first line in the form by which Go's tools know generated files
        let [_, rights, file] = crate::emit::header(&c.name);
        self.line(format!("// Code generated by polypact from {}. DO NOT EDIT.\n//\n// {}\n// {}\n", c.name, rights, file));
        self.line(format!("// Package {} is the {} parser.", package(c), c.name));
        self.line(format!("package {}", package(c)));
        self.line("");
        self.line("import (");
        let errors = self.x.p.code.uses_strings().then_some("errors");
        for imp in errors.into_iter().chain(["math", "sort", "strconv", "strings", "sync", "unicode/utf8"]) {
            self.line(format!("\t{}", go_str(imp)));
        }
        self.host_imports();
        self.line(")");
        self.line("");
        self.table_types();
        self.out.push_str(&super::runtime_for(RUNTIME, c, self.dialects.is_some()));
        self.locales();
        self.line("");
        if self.x.p.code.uses_strings() {
            self.out.push_str(STRINGS);
            self.line("");
        }
        self.token_kinds();
        self.tuple_types();
        self.types();
        self.hosted();
        self.externs();
        self.features();
        self.states();
        self.levels();
        self.actions_and_tables();
        self.lexer();
        self.dialects();
        self.sexp();
        self.api();
    }

    /// `Locales` and the messages
    fn locales(&mut self) {
        let c = self.c;
        if c.locales.is_empty() {
            return;
        }
        let names: Vec<String> = c.locales.iter().map(|l| go_str(&l.name)).collect();
        self.line("");
        self.line("// Locales are the languages of MessageIn.");
        self.line(format!("var Locales = []string{{{}}}", names.join(", ")));
        self.line("");
        self.line("var tyLocales = map[string]map[string]string{");
        for (l, name) in c.locales.iter().zip(names) {
            self.line(format!("\t{}: {{", name));
            for e in &l.entries {
                self.line(format!("\t\t{}: {},", go_str(&e.key), go_str(&e.text)));
            }
            self.line("\t},");
        }
        self.line("}");
        self.line("");
    }

    fn token_kinds(&mut self) {
        self.line("// Token kinds (Token.Kind).");
        self.line("const (");
        for (i, name) in self.x.p.names.terminals.iter().enumerate() {
            let disp = super::kind_name(self.g, self.c, i);
            self.line(format!("\t{} = {} // {}", name, i, disp));
        }
        self.line(")");
        self.line("");
    }

    fn externs(&mut self) {
        let x = self.x;
        if x.p.code.externs.is_empty() {
            self.line("// Externs is empty: the grammar declares no extern functions.");
            self.line("type Externs interface{}");
            self.line("");
            return;
        }
        self.line("// Externs are the extern functions declared in the grammar. Implementations may panic");
        self.line("// with *ActionError to report an error at the rule being reduced.");
        self.line("type Externs interface {");
        for (e, name) in x.p.code.externs.iter().zip(&x.p.names.externs) {
            let ps: Vec<String> = e.params.iter().enumerate().map(|(i, t)| format!("a{} {}", i, x.go(*t))).collect();
            self.line(format!("\t{}({}) {}", name, ps.join(", "), x.go(e.ret)));
        }
        self.line("}");
        self.line("");
    }

    /// `Diagnostics`, the table of the spec's `diagnostic` declarations, `DiagnosticInfoOf`, which
    /// looks a value up in it, and `Levels`, the levels the parse functions report diagnostics at
    /// instead of those the check function gives
    fn levels(&mut self) {
        let c = self.c;
        let Some(dt) = c.diagnostic_type else { return };
        let dn = self.x.name(dt.0 as usize);
        self.line("// Diagnostics are the spec's `diagnostic` declarations, in order (a diagnostic's index is");
        self.line("// that of its constructor).");
        self.line("var Diagnostics = []DiagnosticInfo{");
        for d in &c.diagnostics {
            self.line(format!("\t{{{}, {}}},", go_str(d.code.as_deref().unwrap_or("")), go_str(&d.kebab())));
        }
        self.line("}");
        self.line("");
        self.line("// DiagnosticInfoOf returns the declaration of a diagnostic: its code and name.");
        self.line(format!("func DiagnosticInfoOf(d {}) DiagnosticInfo {{ return Diagnostics[d.tyTag()] }}", dn));
        self.line("");
        let st = &self.x.p.names.levels;
        let fields = &self.x.p.names.level_fields;
        self.line(format!("// {} is the level each diagnostic is reported at. LevelDefault (the zero value) keeps the", st));
        self.line("// level the check function reports it at; LevelNone drops it.");
        self.line(format!("type {} struct {{", st));
        for f in fields {
            self.line(format!("\t{} Level", f));
        }
        self.line("}");
        self.line("");
        self.line("// Get returns the level of the diagnostic with this index in Diagnostics.");
        self.line(format!("func (l *{}) Get(index int) Level {{", st));
        self.line("\tswitch index {");
        for (i, f) in fields.iter().enumerate() {
            self.line(format!("\tcase {}:", i));
            self.line(format!("\t\treturn l.{}", f));
        }
        self.line("\t}");
        self.line("\treturn LevelDefault");
        self.line("}");
        self.line("");
        self.line("// Set sets the level of the diagnostic with this name or code (`duplicate-case`, `PC0703`);");
        self.line("// false if there is none.");
        self.line(format!("func (l *{}) Set(nameOrCode string, level Level) bool {{", st));
        self.line("\tswitch nameOrCode {");
        for (d, f) in c.diagnostics.iter().zip(fields) {
            let mut pats = vec![go_str(&d.kebab())];
            pats.extend(d.code.iter().map(|x| go_str(x)));
            self.line(format!("\tcase {}:", pats.join(", ")));
            self.line(format!("\t\tl.{} = level", f));
        }
        self.line("\tdefault:");
        self.line("\t\treturn false");
        self.line("\t}");
        self.line("\treturn true");
        self.line("}");
        self.line("");
        self.line(format!("func tyLevelOf(l *{}) func(any) Level {{", st));
        self.line("\tif l == nil {");
        self.line("\t\treturn nil");
        self.line("\t}");
        self.line(format!("\treturn func(d any) Level {{ return l.Get(d.({}).tyTag()) }}", dn));
        self.line("}");
        self.line("");
    }

    /// `Features`, the settings of the spec's `feature` declarations, passed to the parse functions
    fn features(&mut self) {
        let c = self.c;
        if c.features.is_empty() {
            return;
        }
        let names = &self.x.p.names;
        for (f, crate::emit::names::FeatureNames { ty: t, values: vs, .. }) in c.features.iter().zip(&names.feature) {
            if f.is_bool() {
                continue;
            }
            self.line(format!("// {} is the value of feature `{}`. The values are ordered as declared.", t, f.name));
            self.line(format!("type {} int", t));
            self.line("");
            self.line("const (");
            for (i, v) in vs.iter().enumerate() {
                if i == 0 {
                    self.line(format!("\t{} {} = iota", v, t));
                } else {
                    self.line(format!("\t{}", v));
                }
            }
            self.line(")");
            self.line("");
        }
        let st = &names.features;
        self.line(format!("// {} selects the grammar the parser accepts: the spec's `feature` declarations.", st));
        self.line(format!("type {} struct {{", st));
        for (f, x) in c.features.iter().zip(&names.feature) {
            let ty = if f.is_bool() { "bool".to_string() } else { x.ty.clone() };
            self.line(format!("\t{} {}", x.field, ty));
        }
        self.line("}");
        self.line("");
        let strides = crate::backend::feature_strides(c);
        self.line(format!("func tyConfig(f {}) int {{", st));
        self.line("\ti := 0");
        for ((f, x), s) in c.features.iter().zip(&names.feature).zip(&strides) {
            if f.is_bool() {
                self.line(format!("\tif f.{} {{", x.field));
                self.line(format!("\t\ti += {}", s));
                self.line("\t}");
            } else {
                self.line(format!("\ti += int(f.{}) * {}", x.field, s));
            }
        }
        self.line("\treturn i");
        self.line("}");
        self.line("");
        self.line(format!("func tyTablesFor(f {}) *tyParseTables {{ return tyTablesAll[tyByConfig[tyConfig(f)]] }}", st));
        self.line("");
    }

    /// The type `States`, and the function for the initial ones
    fn states(&mut self) {
        if !self.c.has_effects() {
            return;
        }
        let x = self.x;
        let (code, names) = (&x.p.code, &x.p.names);
        if code.handlers.is_empty() {
            self.line("type tyStates = struct{}");
            self.line("");
            return;
        }
        let (st, ext) = (&names.states, !self.c.externs.is_empty());
        self.line(format!("// {} are the states of the handlers. New{} gives the initial ones of the spec.", st, st));
        self.line(format!("type {} struct {{", st));
        for (h, f) in code.handlers.iter().zip(&names.state) {
            self.line(format!("\t// The state of handler `{}`", h.name));
            self.line(format!("\t{} {}", f, x.go(h.state)));
        }
        self.line("}");
        self.line("");
        self.line(format!("type tyStates = {}", st));
        self.line("");
        let inits: Vec<String> =
            code.handlers.iter().zip(&names.state).map(|(h, f)| format!("{}: {}", f, body::call(x, h.init, "x", &[], "NoLoc"))).collect();
        let param = if ext { "x Externs" } else { "" };
        self.line(format!("// New{} returns the initial states of the handlers.", st));
        if self.init_fails() {
            self.line(format!("func New{}({}) (s {}, err error) {{", st, param, st));
            self.line("\tdefer func() {");
            self.line("\t\tif r := recover(); r != nil {");
            self.line("\t\t\terr = tyErrorOf(r, NoLoc)");
            self.line("\t\t}");
            self.line("\t}()");
            self.line(format!("\treturn {}{{{}}}, nil", st, inits.join(", ")));
        } else {
            self.line(format!("func New{}({}) {} {{", st, param, st));
            self.line(format!("\treturn {}{{{}}}", st, inits.join(", ")));
        }
        self.line("}");
        self.line("");
    }

    /// Whether an initial state can raise an error
    fn init_fails(&self) -> bool {
        let code = &self.x.p.code;
        code.handlers.iter().any(|h| code.fun(h.init).flags.fails.holds(crate::ir::code::IntModel::Wrap64))
    }

    /// The lines that make `host`, what the actions of a parse get, from the states `given`, of type
    /// `*States`. `failed` returns the error `err`
    fn host(&mut self, given: &str, ext_arg: &str, failed: &str) {
        if self.x.p.names.states.is_empty() {
            self.line(format!("\thost := &tyHost{{Externs: {}}}", ext_arg));
            return;
        }
        let st = self.x.p.names.states.clone();
        let args = if self.c.externs.is_empty() { "" } else { "x" };
        self.line(format!("\thost := &tyHost{{Externs: {}}}", ext_arg));
        self.line(format!("\tif s := {}; s != nil {{", given));
        self.line("\t\thost.s = *s");
        if self.init_fails() {
            self.line(format!("\t}} else if s, err := New{}({}); err != nil {{", st, args));
            self.line(format!("\t\t{}", failed));
            self.line("\t} else {");
            self.line("\t\thost.s = s");
        } else {
            self.line("\t} else {");
            self.line(format!("\t\thost.s = New{}({})", st, args));
        }
        self.line("\t}");
    }

    fn actions_and_tables(&mut self) {
        body::functions(self.x, &mut self.out);
        let actions = body::actions(self.x, &mut self.out);
        if self.c.has_effects() {
            body::guards(self.x, &mut self.out);
        }
        let g = self.g;
        self.line("var tyProds = []tyProd{");
        for (p, f) in actions.iter().enumerate() {
            let pr = &g.prods[p];
            let nesting: Vec<String> = self.x.p.nesting_code(p).iter().map(|x| x.to_string()).collect();
            let nesting = if nesting.is_empty() { "nil".to_string() } else { format!("[]uint16{{{}}}", nesting.join(", ")) };
            self.line(format!("\t{{{}, {}, {}, {}}}, // {}", pr.lhs, pr.rhs.len(), f, nesting, g.show_prod(p, None)));
        }
        self.line("}");
        self.line("");
        let names: Vec<String> =
            (0..g.terminals.len()).map(|i| if i == 0 { go_str("end of input") } else { go_str(g.terminals[i].shown()) }).collect();
        self.line(format!("var tyTermNames = []string{{{}}}", names.join(", ")));
        self.line("");
        let prefer: Vec<String> = g.prods.iter().map(|p| p.prefer.to_string()).collect();
        self.line(format!("var tyPrefer = []bool{{{}}}", prefer.join(", ")));
        self.line("");
        let ntn: Vec<String> = crate::backend::nonterm_names(self.c, g).iter().map(|x| go_str(x)).collect();
        self.line(format!("var tyNtNames = []string{{{}}}", ntn.join(", ")));
        self.line("");
        let lhs: Vec<String> = g.prods.iter().map(|pr| go_str(&g.nonterms[pr.lhs].name)).collect();
        self.line(format!("var tyProdLhs = []string{{{}}}", lhs.join(", ")));
        self.line("");
        self.line("var tyProdRhs = [][]string{");
        for pr in &g.prods {
            let rhs: Vec<String> = pr.rhs.iter().map(|&x| go_str(g.sym_name(x))).collect();
            self.line(format!("\t{{{}}},", rhs.join(", ")));
        }
        self.line("}");
        self.line("");
        let t = &self.tables;
        let mut out = String::new();
        let _ = writeln!(out, "var tyActCells = []tyActCell{{{}}}\n", t.act.literals().join(", "));
        let _ = writeln!(out, "var tyGotoCells = []tyGotoCell{{{}}}\n", t.goto.literals().join(", "));
        out.push_str("var tyKernels = [][][2]int{\n");
        for k in t.kernels() {
            let items: Vec<String> = k.iter().map(|(p, d)| format!("{{{}, {}}}", p, d)).collect();
            let _ = writeln!(out, "\t{{{}}},", items.join(", "));
        }
        out.push_str("}\n\nvar tyErrors = []tyErrInfo{\n");
        for e in &t.errors {
            let _ = writeln!(out, "\t{{{}, {}, {}, {}}},", e.expects, go_str(&e.ctx), e.bracket, e.inside);
        }
        let names: Vec<String> = t.cat_names.iter().map(|x| go_str(x)).collect();
        let _ = writeln!(out, "}}\n\nvar tyCats = {}\n\nvar tyCatNames = []string{{{}}}", Self::nums("Cat", &t.cats), names.join(", "));
        if self.c.has_effects() {
            let _ = writeln!(out, "\nvar tySteps = {}", Self::nums("ReadStep", &t.classify.steps));
        }
        self.line(out);
        let multi = !self.c.features.is_empty();
        for (i, (_, t)) in self.v.tables.iter().enumerate() {
            let name = if multi { format!("tyTables{}", i) } else { "tyTables".to_string() };
            self.parse_tables(i, &name, t);
        }
        if multi {
            let all: Vec<String> = (0..self.v.tables.len()).map(|i| format!("tyTables{}", i)).collect();
            self.line(format!("var tyTablesAll = []*tyParseTables{{{}}}", all.join(", ")));
            let by: Vec<String> = self.v.by_config.iter().map(|i| i.to_string()).collect();
            self.line(format!("var tyByConfig = []int{{{}}}", by.join(", ")));
            self.line("");
        }
    }

    /// The table of one configuration
    fn parse_tables(&mut self, i: usize, name: &str, t: &Tables) {
        self.line(format!("var {} = &tyParseTables{{", name));
        let st = &self.tables.configs[i];
        let fields = [
            ("actCells", "tyActCells".to_string()),
            ("gotoCells", "tyGotoCells".into()),
            ("actBase", Self::nums("ActBase", &st.act_base)),
            ("actDefault", Self::nums("ActDefault", &st.act_default)),
            ("reducing", st.reducing.to_string()),
            ("gotoBase", Self::nums("GotoBase", &st.goto_base)),
            ("prods", "tyProds".into()),
            ("termNames", "tyTermNames".into()),
            ("stateKernel", Self::nums("StateKernel", &st.kernel)),
            ("kernels", "tyKernels".into()),
            ("prodLhs", "tyProdLhs".into()),
            ("prodRhs", "tyProdRhs".into()),
            ("stateError", Self::nums("StateError", &st.error)),
            ("errors", "tyErrors".into()),
            ("cats", "tyCats".into()),
            ("catNames", "tyCatNames".into()),
        ];
        for (field, value) in fields {
            self.line(format!("\t{}: {},", field, value));
        }
        let extra: Vec<String> = crate::backend::glr_extra(self.c, t)
            .iter()
            .map(|((s, k), codes)| {
                let cs: Vec<String> = codes.iter().map(|c| c.to_string()).collect();
                format!("{{{}, {}}}: {{{}}}", s, k, cs.join(", "))
            })
            .collect();
        self.line(format!("\textra: map[[2]int][]int{{{}}},", extra.join(", ")));
        self.line("\tprefer: tyPrefer,");
        self.line("\tntNames: tyNtNames,");
        let r = crate::backend::repair_tables(self.c, self.g);
        let ints = |xs: &[i64]| xs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
        self.line(format!("\trepairTerms: []int{{{}}},", ints(&r.terms)));
        let nts: Vec<String> = r.nts.iter().map(|(n, p)| format!("{{{}, {}}}", n, p)).collect();
        self.line(format!("\trepairNts: [][2]int{{{}}},", nts.join(", ")));
        self.line(format!("\trepair: {},", r.keep));
        self.line(format!("\trecovers: {},", r.recovers));
        self.line(format!("\tbrackets: []int8{{{}}},", ints(&r.brackets)));
        if self.c.has_effects() {
            let k = &self.tables.classify;
            let bases: Vec<String> = k.bases.iter().map(|x| x.to_string()).collect();
            let hidden: Vec<String> = k.hidden.iter().map(|(h, b)| format!("{{{}, {}}}", h, b)).collect();
            let more = format!(
                "\tbases: []uint16{{{}}},\n\twidth: {},\n\treads: {},\n\tsteps: tySteps,\n\thidden: [][2]int{{{}}},\n\tguard: tyGuard,",
                bases.join(", "),
                k.width,
                Self::nums("ReadRow", &k.rows[i]),
                hidden.join(", ")
            );
            self.line(more);
        }
        self.line("}");
        self.line("");
    }

    /// `tyDialects`
    fn dialects(&mut self) {
        let Some(d) = &self.dialects else { return };
        let list = |xs: Vec<String>| xs.join(", ");
        let mut out = String::from("var tyDialects = &tyDialectTables{\n\ttable: func(config int) *tyParseTables { return tyTablesAll[tyByConfig[config]] },\n");
        let lexer = if self.c.tokens_vary { "tyLexersAll[tyLexByConfig[config]]" } else { "tyLexer" };
        let _ = writeln!(out, "\tlexer: func(config int) *tyLexTables {{ return {} }},\n\twhens: [][2]string{{", lexer);
        for w in &d.conditions {
            let _ = writeln!(out, "\t\t{{{}, {}}},", go_str(&w.what), go_str(&w.text));
        }
        let _ = writeln!(out, "\t}},\n\tholds: []uint8{{{}}},\n\tconfigs: {},", list(d.conditions.iter().flat_map(|w| w.holds.iter().map(|&h| (h as u8).to_string())).collect()), d.tries.len());
        let _ = writeln!(out, "\tprods: [][2]uint16{{{}}},", list(d.prod_when.iter().zip(&d.prod_live).map(|(w, l)| format!("{{{}, {}}}", w, l)).collect()));
        let _ = writeln!(out, "\tterms: []uint16{{{}}},", list(d.term_when.iter().map(|w| w.to_string()).collect()));
        let _ = writeln!(out, "\tskips: map[int]int{{{}}},", list(self.lex.as_ref().unwrap().skips.iter().map(|(s, w)| format!("{}: {}", s, w)).collect()));
        let _ = writeln!(out, "\ttries: [][]int{{{}}},\n}}\n", list(d.tries.iter().map(|t| format!("{{{}}}", list(t.iter().map(|k| k.to_string()).collect()))).collect()));
        self.out.push_str(&out);
    }

    fn lexer(&mut self) {
        let c = self.c;
        if c.lexers.is_empty() {
            return;
        }
        let l = self.lex.as_ref().unwrap();
        let tables = [("tyLexClasses", Self::nums("LexClass", &l.class)), ("tyLexTransitions", Self::nums("LexTrans", &l.trans)), ("tyLexAccepts", Self::nums("LexAccept", &l.accept))];
        for (name, t) in tables {
            self.line(format!("var {} = {}", name, t));
            self.line("");
        }
        if c.uses_contexts() {
            let l = self.lex.as_ref().unwrap();
            let special: Vec<String> = l.special.iter().map(|s| format!("{{{}, {}, {}}}", s.kind, s.convert, s.step)).collect();
            let names: Vec<String> = l.context_names.iter().map(|n| go_str(n)).collect();
            self.line(format!("var tyLexSpecial = [][3]int{{{}}}", special.join(", ")));
            self.line("");
            self.line(format!("var tyLexContexts = []string{{{}}}", names.join(", ")));
            self.line("");
        }
        self.converters();
        if !c.tokens_vary {
            self.lexer_tables("tyLexer", 0);
            return;
        }
        // One start state per distinct set of tokens, chosen by the features like the parse tables
        for i in 0..c.lexers.len() {
            self.lexer_tables(&format!("tyLexer{}", i), i);
        }
        let all: Vec<String> = (0..c.lexers.len()).map(|i| format!("tyLexer{}", i)).collect();
        self.line(format!("var tyLexersAll = []*tyLexTables{{{}}}", all.join(", ")));
        let by: Vec<String> = c.lexer_by_config.iter().map(|i| i.to_string()).collect();
        self.line(format!("var tyLexByConfig = []int{{{}}}", by.join(", ")));
        self.line("");
        self.line(format!("func tyLexerFor(f {}) *tyLexTables {{ return tyLexersAll[tyLexByConfig[tyConfig(f)]] }}", self.x.p.names.features));
        self.line("");
    }

    /// Lexer `i`
    fn lexer_tables(&mut self, name: &str, i: usize) {
        let l = self.lex.as_ref().unwrap();
        let mut more = String::new();
        if !self.c.kept.is_empty() {
            let _ = write!(more, ", {}", self.g.terminals.len());
        }
        if self.c.uses_contexts() {
            let starts: Vec<String> = l.context_starts[i].iter().map(|s| s.to_string()).collect();
            let _ = write!(more, ", {}, tyLexSpecial, []int{{{}}}, tyLexContexts", l.special_from, starts.join(", "));
        }
        self.line(format!("var {} = &tyLexTables{{tyLexClasses, {}, tyLexTransitions, tyLexAccepts, {}, tyConverters{}}}", name, l.num_classes, l.starts[i], more));
        self.line("");
    }

    /// The conversions of tokens' texts to their values
    fn converters(&mut self) {
        self.line("var tyConverters = map[int]tyConverter{");
        for (code, k, convert) in layout::conversions(self.c) {
            let tok = &self.c.tokens[k];
            let body = match Some(convert) {
                None => continue,
                Some(Convert::Identity) => "return s".to_string(),
                Some(Convert::Builtin(Builtin::IntOfString)) => "return tyIntOfString(s, l)".to_string(),
                Some(Convert::Builtin(Builtin::FloatOfString)) => "return tyFloatOfString(s, l)".to_string(),
                Some(Convert::Builtin(b)) => panic!("unexpected conversion {:?}", b),
                Some(Convert::Expr(k)) => format!("return {}", body::call(self.x, self.x.p.code.tokens[k], "x", &["s".into()], "l")),
                Some(Convert::Extern(i)) => format!("return x.{}(s)", self.x.p.names.externs[i]),
            };
            self.line(format!("\t{}: func(s string, l Loc, x Externs) any {{ {} }}, // {}", code, body, tok.display()));
        }
        self.line("}");
        self.line("");
    }

    /// `ParseOptions`: what a parse can be told, with the features and levels if the spec has some
    fn parse_options(&mut self, features: bool, levels: bool) {
        self.line("// ParseOptions tells how to parse. The zero value of each field is its default.");
        self.line("type ParseOptions struct {");
        self.line("\t// Stop at this many syntax errors (0: 100). With 1, nothing is done to go on after an error.");
        self.line("\tMaxErrors int");
        self.line("\t// How deep values may be nested (0: 1000; math.MaxInt: no limit). Input that is nested deeper is an error,");
        self.line("\t// since code that follows a value may take stack for each level.");
        self.line("\tMaxDepth int");
        if features {
            self.line("\t// Which grammar the parser accepts");
            self.line(format!("\tFeatures {}", self.x.p.names.features));
        }
        if levels {
            self.line("\t// The level each diagnostic is reported at");
            self.line(format!("\tLevels {}", self.x.p.names.levels));
        }
        if self.c.glr {
            self.line("\t// How much work the parse may take, if the input is ambiguous: this many reductions for each");
            self.line("\t// token read, and for 1000 more (0: 200). An input that takes more is an error.");
            self.line("\tGlrLimit int");
        }
        if !self.x.p.names.states.is_empty() {
            self.line("\t// The states of the handlers at the start (nil: the initial ones of the spec)");
            self.line(format!("\tStates *{}", self.x.p.names.states));
        }
        if self.dialects.is_some() {
            self.line("\t// If set, and the text is of another dialect, it is parsed as that, and what is not of the one that");
            self.line("\t// Features chooses is reported at this level. By default these are syntax errors.");
            self.line("\tLenient Level");
        }
        self.line("\t// If set, it is where the reports of the `#[check]` function go, also those of a parse that succeeds");
        self.line("\tReports *[]Report");
        if !self.c.kept.is_empty() {
            self.line("\t// If set, it gets what the skips with names matched, such as comments (not if the tokens come from");
            self.line("\t// elsewhere)");
            self.line("\tSkipped *SkippedList");
        }
        self.line("}");
        self.line("");
        self.line("func tyOptions(o *ParseOptions) *ParseOptions {");
        self.line("\tif o == nil {");
        self.line("\t\treturn &ParseOptions{}");
        self.line("\t}");
        self.line("\treturn o");
        self.line("}");
        self.line("");
    }

    fn api(&mut self) {
        let c = self.c;
        let has_ext = !c.externs.is_empty();
        let ext_arg = if has_ext { "x" } else { "nil" };
        let lex = if c.tokens_vary { "tyLexerFor(features)" } else { "tyLexer" };
        if !c.lexers.is_empty() {
            let mut params = if has_ext { ", x Externs".to_string() } else { String::new() };
            if c.tokens_vary {
                params.push_str(&format!(", features {}", self.x.p.names.features));
            }
            self.line("// Tokenize splits the input into tokens. The last token is EOF; lexical errors become ERROR tokens.");
            let mut pass = String::new();
            if !c.kept.is_empty() {
                self.line("// skipped, if it is not nil, gets what the skips with names matched.");
                params.push_str(", skipped *SkippedList");
                pass = ", skipped".into();
            }
            self.line(format!("func Tokenize(text string{}) []Token {{ return tyLex({}, text, {}{}) }}", params, lex, ext_arg, pass));
            self.line("");
        }
        let multi = !c.features.is_empty();
        let ext_param = if has_ext { ", x Externs" } else { "" };
        let ext_pass = if has_ext { ", x" } else { "" };
        let has_levels = !self.x.p.names.levels.is_empty();
        let fx = c.has_effects();
        self.parse_options(multi, has_levels);
        for (k, &(rule, _)) in self.g.starts.iter().enumerate() {
            let r = &c.rules[rule];
            let ret = self.x.go(self.x.p.rules[rule]);
            let state = self.v.tables[0].1.start_states[k];
            let base = &self.x.p.names.starts[k].base;
            // `#[check(f)]`: its reports
            let check = self.x.p.code.checks[k];
            let run_check = |f, levels: &str| {
                let level_of = if has_levels { format!("tyLevelOf({})", levels) } else { "nil".to_string() };
                format!("tyRunCheck({}, func(r_ *tyReporter) {{ {} }})", level_of, body::call(self.x, f, ext_arg, &["value".to_string()], "NoLoc"))
            };
            let checked = match check {
                Some(f) => format!("func(value {}) []Report {{ return {} }}", ret, run_check(f, "&o.Levels")),
                None => "nil".into(),
            };
            let failed = format!("return tyResult[{}](nil, false, []*SyntaxError{{err.(*SyntaxError)}}, nil, o.Reports)", ret);
            if !c.lexers.is_empty() {
                self.line(format!("// Parse{} parses the whole input as `{}`. opts may be nil, for the defaults. The error is a", base, r.name));
                self.line("// *ParseError: syntax errors, or reports of the `#[check]` function of which one at least is an");
                self.line("// error. If its HasValue is set, the value is returned beside it.");
                self.line(format!("func Parse{}(text string{}, opts *ParseOptions) ({}, error) {{", base, ext_param, ret));
                let skipped = if c.kept.is_empty() { "" } else { ", tyOptions(opts).Skipped" };
                if self.dialects.is_some() {
                    let (run, max) = if c.glr { ("tyGlrRun", "o.MaxErrors, o.GlrLimit") } else { ("tyRun", "o.MaxErrors") };
                    self.line("\to := tyOptions(opts)");
                    if fx {
                        self.host("o.States", ext_arg, &failed);
                    }
                    self.line("\td := tyDialects");
                    self.line("\tparse := func(k int) (any, bool, []*SyntaxError) {");
                    if fx {
                        self.line("\t\th := *host");
                    }
                    self.line(format!("\t\treturn {}(d.table(k), {}, tyLex(d.lexer(k), text, {}{}), {}, o.MaxDepth, {})", run, state, ext_arg, skipped, max, if fx { "&h" } else { ext_arg }));
                    self.line("\t}");
                    self.line(format!("\tv, ok, errs, first := tyRunDialects(parse, d, tyConfig(o.Features), {}, text, o.MaxErrors, tyLimits{{{}, o.MaxDepth}}, {}, o.Lenient)", state, if c.glr { "o.GlrLimit" } else { "0" }, if fx { "host" } else { ext_arg }));
                    self.line(format!("\treturn tyResult[{}](v, ok, errs, {}, o.Reports, first...)", ret, checked));
                } else {
                    let olex = if c.tokens_vary { "tyLexerFor(tyOptions(opts).Features)" } else { "tyLexer" };
                    self.line(format!("\treturn Parse{}Tokens(tyLex({}, text, {}{}){}, opts)", base, olex, ext_arg, skipped, ext_pass));
                }
                self.line("}");
                self.line("");
            }
            self.line(format!("// Parse{}Tokens parses a token sequence produced by an external lexer as `{}`. It may leave", base, r.name));
            self.line("// out EOF (kind 0) at the end. ERROR tokens are reported as errors.");
            self.line(format!("func Parse{}Tokens(tokens []Token{}, opts *ParseOptions) ({}, error) {{", base, ext_param, ret));
            self.line("\to := tyOptions(opts)");
            let otables = if multi { "tyTablesFor(o.Features)" } else { "tyTables" };
            let (run, max) = if c.glr { ("tyGlrRun", "o.MaxErrors, o.GlrLimit") } else { ("tyRun", "o.MaxErrors") };
            if fx {
                self.host("o.States", ext_arg, &failed);
            }
            self.line(format!("\tv, ok, errs := {}({}, {}, tokens, {}, o.MaxDepth, {})", run, otables, state, max, if fx { "host" } else { ext_arg }));
            self.line(format!("\treturn tyResult[{}](v, ok, errs, {}, o.Reports)", ret, checked));
            self.line("}");
            self.line("");
            // `Check<Rule>`: the check function on a value of the rule
            if let Some(f) = check {
                let xp = if has_ext { "x Externs, " } else { "" };
                let lp = if !has_levels { String::new() } else { format!(", levels *{}", self.x.p.names.levels) };
                self.line(format!("// Check{} returns what `#[check]` reports on a value of `{}`, in the order it reports it.", base, r.name));
                self.line("// An error raised in the check function (`fail`) is the last report, an error.");
                self.line(format!("func Check{}({}value {}{}) []Report {{", base, xp, ret, lp));
                self.line(format!("\treturn {}", run_check(f, "levels")));
                self.line("}");
                self.line("");
            }
            if !c.glr {
                let start_param = if multi { format!("{}, features {}", ext_param, self.x.p.names.features) } else { ext_param.to_string() };
                let tables = if multi { "tyTablesFor(features)" } else { "tyTables" };
                self.line(format!("// Start{} is the entry point of the checkpoint API.", base));
                if fx {
                    let states = &self.x.p.names.states;
                    let mut params = start_param.trim_start_matches(", ").to_string();
                    if !states.is_empty() {
                        self.line("// states: those of the handlers (nil: the initial ones of the spec).");
                        params += &format!("{}states *{}", if params.is_empty() { "" } else { ", " }, states);
                    }
                    // An initial state may raise an error
                    self.line(format!("func Start{}({}) {} {{", base, params, if self.init_fails() { "Checkpoint" } else { "*InputNeeded" }));
                    self.host("states", ext_arg, "return &Rejected{err.(*SyntaxError), []*SyntaxError{err.(*SyntaxError)}}");
                    self.line(format!("\treturn tyStart({}, {}, host)", tables, state));
                    self.line("}");
                    self.line("");
                    continue;
                }
                self.line(format!("func Start{}({}) *InputNeeded {{ return tyStart({}, {}, {}) }}", base, start_param.trim_start_matches(", "), tables, state, ext_arg));
                self.line("");
            }
        }
    }
}
