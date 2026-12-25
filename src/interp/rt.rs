//! The Rust backend's runtime (`backend/rust/runtime.rs`), built into polypact. Its tables are
//! built at run time and leaked to get the `'static` lifetime the runtime expects, and actions
//! are closures that evaluate the spec's actions (see `super`). Everything else (lexing, LR
//! parsing, recovery, repairs, GLR, error messages) is the code the generated Rust parsers run.

#![allow(dead_code, unused_variables, unused_mut, unreachable_code, clippy::all)]

use std::any::Any;
use std::fmt;
use std::rc::Rc;
use std::rc::Rc as TyRc;

use crate::backend::layout::ParseLayout;
use crate::elab::Checked;
use crate::grammar::dialects::Dialects;
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants};
use crate::ir::Nesting;

pub trait Externs {}
pub struct NoExterns;
impl Externs for NoExterns {}
static NO_EXTERNS: NoExterns = NoExterns;

/// A semantic value on the parser stack. The interpreter keeps its values in `Rc`s; the
/// generated parsers' arena values have a lifetime, which this alias ignores.
pub type Value = Rc<dyn Any>;

/// A value as the runtime holds it: the runtime's values have the lifetime of the input and
/// the arena they live in, which the interpreter's `Rc`s do not need.
#[derive(Clone)]
pub struct TyV<'a>(pub Value, std::marker::PhantomData<&'a ()>);

impl<'a> TyV<'a> {
    pub fn new(v: Value) -> Self {
        TyV(v, std::marker::PhantomData)
    }
}

/// What the parser and the evaluation of the actions share: the current states of the handlers
pub type Host = Rc<std::cell::RefCell<Value>>;

/// What the runtime passes to actions: the interpreter needs only the (empty) externs.
#[derive(Clone, Copy)]
struct TyCx<'a> {
    x: &'a dyn Externs,
    s: &'a Host,
    /// Gets the steps of a GLR parser
    watch: Option<&'a TyGlrWatch<'a>>,
}

type TyGlrWatch<'a> = dyn for<'g, 's, 't> Fn(&TyParseTables, &TyGss<'g>, &[usize], TyGlrEvent<'s, 't>) + 'a;

impl TyCx<'_> {
    fn tell(&self, t: &TyParseTables, g: &TyGss<'_>, frontier: &[usize], event: TyGlrEvent<'_, '_>) {
        if let Some(watch) = self.watch {
            watch(t, g, frontier, event);
        }
    }
}

/// The states of all handlers, a `Vec<Val>`. What a spec does not have is empty: the interpreter
/// always has the runtime for effects and guards
type TyStates<'a> = Value;

type TyGuardFn = &'static dyn for<'a> Fn(usize, &TyV<'a>, Loc, TyCx<'a>) -> TyResult<bool>;

fn ty_get_states<'a>(cx: TyCx<'a>) -> TyStates<'a> {
    cx.s.borrow().clone()
}

fn ty_set_states<'a>(cx: TyCx<'a>, states: &TyStates<'a>) {
    *cx.s.borrow_mut() = states.clone();
}

type TyActionFn = &'static dyn for<'a> Fn(&[TyV<'a>], &[Loc], Loc, TyCx<'a>) -> TyResult<TyV<'a>>;
type TyConvertFn = &'static dyn for<'a> Fn(usize, &'a str, Loc, TyCx<'a>) -> Option<TyResult<TyV<'a>>>;

fn ty_unit<'a>() -> TyV<'a> {
    // One shared value per thread: tokens without a value and markers are common
    thread_local!(static TY_UNIT: Value = Rc::new(()));
    TyV::new(TY_UNIT.with(|u| u.clone()))
}

/// The value of the error symbol (and of an ERROR token)
fn ty_err_val<'a>(_cx: TyCx<'a>, e: &SyntaxError) -> TyV<'a> {
    TyV::new(Rc::new(e.clone()))
}

fn ty_val_err(v: &TyV<'_>) -> Option<SyntaxError> {
    v.0.downcast_ref::<SyntaxError>().cloned()
}

fn ty_check_token<'a>(_t: &TyParseTables, _cx: TyCx<'a>, tok: Token<'a>) -> Token<'a> {
    tok
}

// The widest table formats, which generated parsers use only for tables that need them
type TyActCells = TyCells<8>;
type TyGotoCells = TyCells<8>;
type TyActBase = TyNums<4>;
type TyActDefault = TyNums<4>;
type TyGotoBase = TyNums<4>;
type TyStateKernel = TyNums<4>;
type TyStateError = TyNums<4>;
type TyCat = TyNums<4>;
type TyLexClass = TyNums<4>;
type TyLexTrans = TyNums<4>;
type TyLexAccept = TyNums<4>;
type TyReadRow = TyNums<4>;
type TyReadStep = TyNums<4>;

mod glr_trace;

include!("../backend/rust/runtime.rs");
include!("../backend/rust/strings.rs");

use super::Val;

/// The value of a function on strings
pub fn string_prim(p: crate::ir::code::Prim, x: &[&Val]) -> Val {
    use crate::ir::code::Prim;
    let s = |i: usize| match x[i] {
        Val::Str(s) => &**s,
        _ => unreachable!("not a string"),
    };
    let int = |i: usize| match x[i] {
        Val::Int(n) => *n,
        _ => unreachable!("not an integer"),
    };
    match p {
        Prim::StrLen => Val::Int(ty_str_len(s(0))),
        Prim::StrContains => Val::Bool(s(0).contains(s(1))),
        Prim::StartsWith => Val::Bool(s(0).starts_with(s(1))),
        Prim::EndsWith => Val::Bool(s(0).ends_with(s(1))),
        Prim::Slice => Val::str(ty_slice(s(0), int(1), int(2))),
        Prim::Replace => Val::str(&ty_replace(s(0), s(1), s(2))),
        Prim::Trim => Val::str(s(0).trim_matches(TY_SPACE)),
        Prim::TrimStart => Val::str(s(0).trim_start_matches(TY_SPACE)),
        Prim::TrimEnd => Val::str(s(0).trim_end_matches(TY_SPACE)),
        Prim::ToLower => Val::str(&s(0).to_ascii_lowercase()),
        Prim::ToUpper => Val::str(&s(0).to_ascii_uppercase()),
        Prim::Split => Val::List(ty_split(s(0), s(1)).into_iter().map(Val::str).collect()),
        Prim::JoinWith => {
            let Val::List(xs) = x[0] else { unreachable!("not a list") };
            let xs: Vec<&str> = xs.iter().map(|x| if let Val::Str(s) = x { &**s } else { unreachable!("not a string") }).collect();
            Val::str(&xs.join(s(1)))
        }
        Prim::IntToFloat => Val::Float(int(0) as f64),
        Prim::FloatToStr => match x[0] {
            Val::Float(f) => Val::str(&ty_sexp_float(*f)),
            _ => unreachable!("not a float"),
        },
        _ => unreachable!("not a function on strings"),
    }
}

pub fn int_of_base(s: &str, base: i64, loc: Loc) -> Result<i64, ActionError> {
    Ok(ty_int_of_base(s, base, loc)?)
}

pub fn hex_float(s: &str, loc: Loc) -> Result<f64, ActionError> {
    Ok(ty_hex_float(s, loc)?)
}

pub fn unescape(s: &str, loc: Loc) -> Result<String, ActionError> {
    Ok(ty_unescape(s, loc)?)
}

#[cfg(test)]
mod expected_tests;

/// A production's action
pub type ActionImpl = Box<dyn Fn(&[Value], &[Loc], Loc) -> Result<Value, ActionError>>;
/// The guard of a hidden terminal, on the token's value and location
pub type GuardImpl = Box<dyn Fn(usize, &Value, Loc) -> Result<bool, ActionError>>;
/// The conversion of a token's text to its value (None: the token has no value)
pub type ConvertImpl = Box<dyn Fn(usize, &str, Loc) -> Option<Result<Value, ActionError>>>;

// Conversions do not use the states
thread_local!(static NO_STATES: &'static Host = Box::leak(Box::new(Host::new(std::cell::RefCell::new(unit())))));

/// The parse tables of one configuration
#[derive(Clone, Copy)]
pub struct ParseTables(&'static TyParseTables, &'static Host);

/// The lexer of one configuration
#[derive(Clone, Copy)]
pub struct LexTables(&'static TyLexTables);

/// The closure as one that works for every lifetime of the values (closures are not inferred
/// to be higher-ranked in their return types)
fn hr_action<F: for<'a> Fn(&[TyV<'a>], &[Loc], Loc, TyCx<'a>) -> TyResult<TyV<'a>>>(f: F) -> F {
    f
}

fn hr_convert<F: for<'a> Fn(usize, &'a str, Loc, TyCx<'a>) -> Option<TyResult<TyV<'a>>>>(f: F) -> F {
    f
}

fn leak<T>(v: Vec<T>) -> &'static [T] {
    Box::leak(v.into_boxed_slice())
}

fn lstr(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

/// The parts of the tables that all configurations share
pub struct Shared {
    layout: ParseLayout,
    act_cells: &'static [u8],
    goto_cells: &'static [u8],
    kernels: &'static [&'static [(usize, usize)]],
    errors: &'static [TyErrInfo],
    cats: &'static [u8],
    cat_names: &'static [&'static str],
    prods: &'static [(usize, usize, TyActionFn, &'static [u16])],
    term_names: &'static [&'static str],
    prod_lhs: &'static [&'static str],
    prod_rhs: &'static [&'static [&'static str]],
    prefer: &'static [bool],
    nt_names: &'static [&'static str],
    repair_terms: &'static [i32],
    repair_nts: &'static [(usize, usize)],
    repair: bool,
    recovers: bool,
    brackets: &'static [i8],
    bases: &'static [u16],
    steps: &'static [u8],
    hidden: &'static [(usize, usize)],
    guard: TyGuardFn,
    host: &'static Host,
}

fn hr_guard<F: for<'a> Fn(usize, &TyV<'a>, Loc, TyCx<'a>) -> TyResult<bool>>(f: F) -> F {
    f
}

pub fn shared(c: &Checked, g: &Grammar, v: &Variants, actions: Vec<ActionImpl>, nesting: &[Option<Nesting>], guard: GuardImpl, host: Host) -> Shared {
    let prods = g
        .prods
        .iter()
        .zip(actions)
        .zip(nesting)
        .map(|((p, a), nesting)| {
            let f: TyActionFn = Box::leak(Box::new(hr_action(move |v, l, loc, _x| {
                let v: Vec<Value> = v.iter().map(|x| x.0.clone()).collect();
                a(&v, l, loc).map(TyV::new)
            })));
            let nesting = nesting.iter().flat_map(|n| std::iter::once(u16::from(n.adds)).chain(n.of.iter().map(|&j| j as u16)));
            (p.lhs, p.rhs.len(), f, leak(nesting.collect()))
        })
        .collect();
    let term_names = (0..g.terminals.len()).map(|i| if i == 0 { "end of input" } else { lstr(g.terminals[i].shown()) }).collect();
    let repairs = crate::backend::repair_tables(c, g);
    let mut layout = crate::backend::layout::parse_layout(c, g, v);
    layout.widen();
    let kernels = leak(layout.kernels().into_iter().map(leak).collect());
    let errors = layout.errors.iter();
    let errors = errors.map(|e| TyErrInfo { expects: e.expects, ctx: lstr(&e.ctx), bracket: e.bracket as i32, inside: e.inside }).collect();
    Shared {
        act_cells: leak(layout.act.bytes()),
        goto_cells: leak(layout.goto.bytes()),
        kernels,
        errors: leak(errors),
        cats: leak(layout.cats.bytes()),
        cat_names: leak(layout.cat_names.iter().map(|x| lstr(x)).collect()),
        bases: leak(layout.classify.bases.iter().map(|&x| x as u16).collect()),
        steps: leak(layout.classify.steps.bytes()),
        hidden: leak(layout.classify.hidden.clone()),
        guard: Box::leak(Box::new(hr_guard(move |k, v, loc, _x| guard(k, &v.0, loc)))),
        host: Box::leak(Box::new(host)),
        layout,
        prods: leak(prods),
        term_names: leak(term_names),
        prod_lhs: leak(g.prods.iter().map(|p| lstr(&g.nonterms[p.lhs].name)).collect()),
        prod_rhs: leak(g.prods.iter().map(|p| leak(p.rhs.iter().map(|&x| lstr(g.sym_name(x))).collect())).collect()),
        prefer: leak(g.prods.iter().map(|p| p.prefer).collect()),
        nt_names: leak(crate::backend::nonterm_names(c, g).iter().map(|x| lstr(x)).collect()),
        repair_terms: leak(repairs.terms.iter().map(|&x| x as i32).collect()),
        repair_nts: leak(repairs.nts),
        repair: repairs.keep,
        recovers: repairs.recovers,
        brackets: leak(repairs.brackets.iter().map(|&x| x as i8).collect()),
    }
}

/// The tables of configuration `i`, as `backend::rust` writes them (`parse_tables`).
pub fn parse_tables(c: &Checked, i: usize, t: &Tables, sh: &Shared) -> ParseTables {
    let extra = crate::backend::glr_extra(c, t).into_iter().map(|(k, codes)| (k, leak(codes.iter().map(|&x| x as i32).collect()))).collect();
    let st = &sh.layout.configs[i];
    let tables = TyParseTables {
        act_cells: TyCells::new(sh.act_cells),
        goto_cells: TyCells::new(sh.goto_cells),
        act_base: TyNums::new(leak(st.act_base.bytes())),
        act_default: TyNums::new(leak(st.act_default.bytes())),
        reducing: st.reducing,
        goto_base: TyNums::new(leak(st.goto_base.bytes())),
        prods: sh.prods,
        term_names: sh.term_names,
        state_kernel: TyNums::new(leak(st.kernel.bytes())),
        kernels: sh.kernels,
        prod_lhs: sh.prod_lhs,
        prod_rhs: sh.prod_rhs,
        state_error: TyNums::new(leak(st.error.bytes())),
        errors: sh.errors,
        cats: TyNums::new(sh.cats),
        cat_names: sh.cat_names,
        extra: leak(extra),
        prefer: sh.prefer,
        nt_names: sh.nt_names,
        repair_terms: sh.repair_terms,
        repair_nts: sh.repair_nts,
        repair: sh.repair,
        recovers: sh.recovers,
        brackets: sh.brackets,
        bases: sh.bases,
        width: sh.layout.classify.width,
        reads: TyNums::new(leak(sh.layout.classify.rows[i].bytes())),
        steps: TyNums::new(sh.steps),
        hidden: sh.hidden,
        guard: sh.guard,
    };
    ParseTables(Box::leak(Box::new(tables)), sh.host)
}

/// The lexers, as `backend::rust` writes them (`lexer`).
/// Also the states that accept a skip with a condition.
pub fn lex_tables(c: &Checked, d: Option<&Dialects>, convert: &'static ConvertImpl) -> (Vec<LexTables>, Vec<(usize, usize)>) {
    let mut l = crate::backend::layout::lex_layout(c, d);
    l.widen();
    let (class, trans, accept) = (leak(l.class.bytes()), leak(l.trans.bytes()), leak(l.accept.bytes()));
    let special = leak(l.special.iter().map(|s| (s.kind, s.convert, s.step)).collect());
    let contexts = leak(l.context_names.iter().map(|n| &*Box::leak(n.clone().into_boxed_str())).collect());
    let kinds = l.special_from - c.kept.len();
    let convert: TyConvertFn = Box::leak(Box::new(hr_convert(move |k, s, loc, _x| convert(k, s, loc).map(|r| r.map(TyV::new)))));
    let table = |starts: &Vec<usize>| TyLexTables {
        byte_class: TyNums::new(class),
        num_classes: l.num_classes,
        trans: TyNums::new(trans),
        accept: TyNums::new(accept),
        start: starts[0],
        convert,
        kinds,
        special_from: l.special_from,
        special,
        starts: leak(starts.clone()),
        contexts,
    };
    (l.context_starts.iter().map(|s| LexTables(Box::leak(Box::new(table(s))))).collect(), l.skips)
}

/// What the parser knows about other dialects
#[derive(Clone, Copy)]
pub struct OtherDialects(&'static TyDialects);

pub fn dialects(d: &Dialects, c: &Checked, v: &Variants, tables: &[ParseTables], lexers: &[LexTables], skips: Vec<(usize, usize)>) -> OtherDialects {
    let whens = d.conditions.iter().map(|w| (lstr(&w.what), lstr(&w.text))).collect();
    let tries: Vec<&'static [u8]> = d.tries.iter().map(|t| leak(t.iter().map(|&x| x as u8).collect())).collect();
    OtherDialects(Box::leak(Box::new(TyDialects {
        tables: leak(tables.iter().map(|t| t.0).collect()),
        by_config: leak(v.by_config.clone()),
        lexers: leak(lexers.iter().map(|l| l.0).collect()),
        lex_by_config: leak(c.lexer_by_config.clone()),
        whens: leak(whens),
        holds: leak(d.conditions.iter().flat_map(|w| w.holds.iter().map(|&h| h as u8)).collect()),
        configs: d.tries.len(),
        prods: leak(d.prod_when.iter().zip(&d.prod_live).map(|(&w, &l)| (w as u16, l as u16)).collect()),
        terms: leak(d.term_when.iter().map(|&w| w as u16).collect()),
        skips: leak(skips.into_iter().map(|(s, w)| (s as u32, w as u16)).collect()),
        tries: leak(tries),
        glr: c.glr,
        fx: c.has_effects(),
    })))
}

/// The nearest configuration that takes the text after these errors, and why the chosen one does not. `limits`: of a
/// GLR parser and of the depth. `states`: of the handlers at the start
pub fn dialect(d: OtherDialects, t: ParseTables, chosen: usize, state: usize, text: &str, limits: (usize, usize), errors: &[SyntaxError], states: Value) -> Option<(usize, Vec<SyntaxError>)> {
    if ty_misread(errors) { ty_dialect(d.0, chosen, state, text, limits.0, limits.1, TyCx { x: &NO_EXTERNS, s: t.1, watch: None }, states) } else { None }
}

/// The errors with `why` in place of those of the grammar
pub fn requires(errors: Vec<SyntaxError>, why: Vec<SyntaxError>, max_errors: usize) -> Vec<SyntaxError> {
    ty_requires(errors, why, max_errors)
}

/// The errors that say why the chosen configuration does not take the text
pub fn reasons(errors: Vec<SyntaxError>, why: Vec<SyntaxError>) -> Vec<SyntaxError> {
    ty_reasons(errors, why)
}

/// Such an error as a report
pub fn lenient(e: SyntaxError, level: Level) -> Report<super::Val> {
    ty_report(level, None, ty_unfailed(e))
}

/// A token without a value
pub fn plain_token(kind: usize, text: &str, loc: Loc) -> Token<'_> {
    Token { kind, value: ty_unit(), loc, text }
}

/// The tokens, and what the skips with names matched
pub fn tokenize(l: LexTables, text: &str) -> (Vec<Token<'_>>, SkippedList) {
    // Conversions do not use the states
    thread_local!(static NO_STATES: &'static Host = Box::leak(Box::new(Host::new(std::cell::RefCell::new(unit())))));
    let mut lexer = ty_lexer_new(l.0, text, TyCx { x: &NO_EXTERNS, s: NO_STATES.with(|s| *s), watch: None });
    (lexer.by_ref().collect(), lexer.skipped)
}

/// Reductions per token that a GLR parser may make, unless `glr_limit` says otherwise
pub const GLR_LIMIT: usize = TY_GLR_LIMIT;

/// Parse, going on after errors, up to `max_errors` of them (0: the default): the value, if there is
/// one, and the errors. `glr_limit`: with `#[glr]`, reductions per token (0: the default). `states`: of the
/// handlers at the start; at the end they are in the `Host`.
///
/// This is the loop that goes on after errors from the start, without the fast one: externs and `trace`
/// are seen here, so nothing runs twice.
pub fn run(t: ParseTables, glr_limit: Option<usize>, state: usize, tokens: Vec<Token<'_>>, max_errors: usize, max_depth: usize, states: Value) -> (Option<Value>, Vec<SyntaxError>) {
    let cx = TyCx { x: &NO_EXTERNS, s: t.1, watch: None };
    let (v, errors) = match glr_limit {
        Some(limit) => ty_glr_run(t.0, state, tokens.into_iter(), max_errors, limit, max_depth, cx),
        None => ty_go_on(t.0, ty_start(t.0, state, cx, states).with_max_depth(max_depth), &mut tokens.into_iter(), None, max_errors),
    };
    (v.map(|v| v.0), errors)
}

/// The errors after which a parse stops, unless the caller says otherwise
pub const MAX_ERRORS: usize = TY_MAX_ERRORS;

/// `run` for a GLR parser, with its steps in `out`. The errors that the actions make come after the steps: the second number
/// is how many of the errors are in `out`. The limits are those of `run`: reductions per token, errors, and depth
pub fn trace_glr(t: ParseTables, state: usize, tokens: Vec<Token<'_>>, (limit, max_errors, max_depth): (usize, usize, usize), items: bool, out: &mut String) -> (Option<Value>, Vec<SyntaxError>, usize) {
    let trace = std::cell::RefCell::new(glr_trace::GlrTrace::new(items));
    let watch = |t: &TyParseTables, g: &TyGss<'_>, frontier: &[usize], e: TyGlrEvent<'_, '_>| trace.borrow_mut().event(t, g, frontier, e);
    let cx = TyCx { x: &NO_EXTERNS, s: t.1, watch: Some(&watch) };
    let (v, errors) = ty_glr_run(t.0, state, tokens.into_iter(), max_errors, limit, max_depth, cx);
    let trace = trace.borrow();
    out.push_str(&trace.out);
    (v.map(|v| v.0), errors, trace.errors)
}

/// The checkpoint API's start
pub fn start<'a>(t: ParseTables, state: usize, states: Value) -> Checkpoint<'a> {
    ty_start(t.0, state, TyCx { x: &NO_EXTERNS, s: t.1, watch: None }, states)
}

/// What a step of a parse that goes on after errors is going to do, or has done
pub enum Next {
    /// Offer the next token
    Read,
    /// Offer a symbol that a repair made up: its name, and whether it is a nonterminal
    Insert(String, bool),
}

/// How a parse went on after an error
pub enum Went {
    /// The names of what is inserted, and whether the parse keeps its value
    Repaired(Vec<String>, bool),
    /// Without the lexical error
    LeftOut,
    /// Without the value of the action that failed, of this production
    Void(usize),
    /// By popping the stack, or not at all
    Recovered,
}

/// The parse of `run` in single steps
pub struct Steps<'a, 't> {
    t: ParseTables,
    rest: TyRest<'a, 't>,
    max: usize,
}

impl<'a, 't> Steps<'a, 't> {
    pub fn new(t: ParseTables, cp: &Checkpoint<'a>, tokens: &'t mut dyn Iterator<Item = Token<'a>>, max: usize) -> Self {
        Steps { t, rest: ty_rest(cp, tokens, None), max: if max == 0 { TY_MAX_ERRORS } else { max } }
    }

    /// The number of the errors, if there are as many as the caller wants
    pub fn full(&self, cp: &Checkpoint<'a>) -> Option<usize> {
        ty_full(cp, self.max).map(|e| e.len())
    }

    /// The tokens that were read, but not offered yet
    pub fn ahead(&self) -> usize {
        self.rest.buf.len()
    }

    /// There is no value at the end
    pub fn lost(&self) -> bool {
        self.rest.lost
    }

    fn name(&self, x: &TyInsert<'a>) -> String {
        x.nt.map_or_else(|| self.t.0.term_names[x.tok.kind], |nt| self.t.0.nt_names[nt]).to_string()
    }

    pub fn next(&self) -> Next {
        self.rest.pending.front().map_or(Next::Read, |x| Next::Insert(self.name(x), x.nt.is_some()))
    }

    pub fn step(&mut self, cp: &Checkpoint<'a>) -> Checkpoint<'a> {
        self.rest.step(self.t.0, cp.clone())
    }

    pub fn go_on(&mut self, h: &HandlingError<'a>) -> (Went, Checkpoint<'a>) {
        let before = self.rest.since;
        let lost = std::mem::take(&mut self.rest.lost);
        let cp = self.step(&Checkpoint::HandlingError(h.clone()));
        let now = self.rest.lost;
        self.rest.lost |= lost;
        let went = if self.rest.since == 0 && before > 0 {
            Went::Repaired(self.rest.pending.iter().map(|x| self.name(x)).collect(), !now)
        } else if now && h.consume {
            Went::LeftOut
        } else if let (true, Some(p)) = (now, h.reduce) {
            Went::Void(p)
        } else {
            Went::Recovered
        };
        (went, cp)
    }
}

/// Whether the symbol on top of the stack has no value
pub fn void(env: &Env<'_>) -> bool {
    env.top.void
}

/// Whether both have the same stack
pub fn same_stack(a: &Env<'_>, b: &Env<'_>) -> bool {
    TyRc::ptr_eq(&a.top, &b.top)
}

pub fn value<T: 'static>(v: T) -> Value {
    Rc::new(v)
}

pub fn unit() -> Value {
    ty_unit().0
}

pub fn error(message: &str, loc: Loc) -> ActionError {
    ty_err(message, loc)
}

/// `error` for a message in the form of `elab::locale`
pub fn error_of(source: &str, loc: Loc) -> ActionError {
    ty_fail(source, loc)
}

pub fn quote(s: &str) -> String {
    ty_quote(s)
}

pub fn syntax_error(e: ActionError) -> SyntaxError {
    ty_action_error(e)
}

pub fn report(level: Level, diagnostic: Option<super::Val>, e: ActionError) -> Report<super::Val> {
    ty_report(level, diagnostic, e)
}

/// A message and how many other errors there are
pub fn and_more(first: &str, others: usize) -> String {
    match others {
        0 => first.to_string(),
        1 => ty_msg("{0} (and 1 more error)", &[first]),
        n => ty_msg("{0} (and {1} more errors)", &[first, &n.to_string()]),
    }
}

/// The message of an error or a report in a language, whose messages are sorted
pub fn translate(source: &str, table: &[(&str, &str)]) -> String {
    ty_render(source, table)
}

/// An integer operator (`+`, `/`, `<<`, ...; not the comparisons) on 64-bit two's complement
/// values, as in the generated parsers: wrapping, with the errors of `/`, `%` and the shifts.
pub fn int_op(op: crate::ast::BinOp, x: i64, y: i64, loc: Loc) -> Result<i64, ActionError> {
    use crate::ast::BinOp::*;
    Ok(match op {
        Add => x.wrapping_add(y),
        Sub => x.wrapping_sub(y),
        Mul => x.wrapping_mul(y),
        Div => ty_int_div(x, y, loc)?,
        Rem => ty_int_rem(x, y, loc)?,
        BitAnd => x & y,
        BitOr => x | y,
        BitXor => x ^ y,
        Shl => ty_int_shl(x, y, loc)?,
        Shr => ty_int_shr(x, y, loc)?,
        _ => unreachable!("not an integer operator: {:?}", op),
    })
}

pub fn int_of_string(s: &str, loc: Loc) -> Result<i64, ActionError> {
    ty_int_of_string(s, loc)
}

pub fn float_of_string(s: &str, loc: Loc) -> Result<f64, ActionError> {
    ty_float_of_string(s, loc)
}

/// The location of slots `[lo, hi)` of a right-hand side (`$loc` of an inlined action).
pub fn range_loc(locs: &[Loc], lo: usize, hi: usize, loc: Loc) -> Loc {
    ty_range_loc(locs, lo, hi, loc)
}

pub fn sexp_str(s: &str) -> String {
    ty_sexp_str(s)
}

pub fn sexp_float(f: f64) -> String {
    ty_sexp_float(f)
}
