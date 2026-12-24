//! The Rust backend's runtime (`backend/rust/runtime.rs`), built into polypact. Its tables are
//! built at run time and leaked to get the `'static` lifetime the runtime expects, and actions
//! are closures that evaluate the spec's actions (see `super`). Everything else (lexing, LR
//! parsing, recovery, repairs, GLR, error messages) is the code the generated Rust parsers run.

#![allow(dead_code, unused_variables, unused_mut, clippy::all)]

use std::any::Any;
use std::fmt;
use std::rc::Rc;
use std::rc::Rc as TyRc;

use crate::backend::layout::ParseLayout;
use crate::elab::Checked;
use crate::grammar::lalr::Tables;
use crate::grammar::{Grammar, Variants};

pub trait Externs {}
pub struct NoExterns;
impl Externs for NoExterns {}
static NO_EXTERNS: NoExterns = NoExterns;

/// A semantic value on the parser stack. The interpreter keeps its values in `Rc`s; the
/// generated parsers' arena values have a lifetime, which this alias ignores.
pub type Value = Rc<dyn Any>;

/// A value as the runtime holds it: the runtime's values have the lifetime of the input and
/// the arena they live in, which the interpreter's `Rc`s do not need. On a frame of a spec with
/// effects, also the handlers' states after the frame's shift or reduction (see `fx`).
#[derive(Clone)]
pub struct TyV<'a>(pub Value, pub Option<Value>, std::marker::PhantomData<&'a ()>);

impl<'a> TyV<'a> {
    pub fn new(v: Value) -> Self {
        TyV(v, None, std::marker::PhantomData)
    }
}

/// What the runtime passes to actions: the interpreter needs only the (empty) externs.
#[derive(Clone, Copy)]
struct TyCx<'a> {
    x: &'a dyn Externs,
}

const TY_CX: TyCx<'static> = TyCx { x: &NO_EXTERNS };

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

include!("../backend/rust/runtime.rs");

pub mod fx;
#[cfg(test)]
mod expected_tests;

/// A production's action
pub type ActionImpl = Box<dyn Fn(&[Value], &[Loc], Loc) -> Result<Value, ActionError>>;
/// The conversion of a token's text to its value (None: the token has no value)
pub type ConvertImpl = Box<dyn Fn(usize, &str, Loc) -> Option<Result<Value, ActionError>>>;

/// The parse tables of one configuration
#[derive(Clone, Copy)]
pub struct ParseTables(&'static TyParseTables);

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
    prods: &'static [(usize, usize, TyActionFn)],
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
}

/// `states`: the current states of the handlers, if the spec has some
pub fn shared(c: &Checked, g: &Grammar, v: &Variants, actions: Vec<ActionImpl>, states: Option<Rc<std::cell::RefCell<Value>>>) -> Shared {
    let prods = g
        .prods
        .iter()
        .zip(actions)
        .map(|(p, a)| {
            let states = states.clone();
            let f: TyActionFn = Box::leak(Box::new(hr_action(move |v, l, loc, _x| {
                let v: Vec<Value> = v.iter().map(|x| x.0.clone()).collect();
                a(&v, l, loc).map(|v| TyV(v, states.as_ref().map(|s| s.borrow().clone()), std::marker::PhantomData))
            })));
            (p.lhs, p.rhs.len(), f)
        })
        .collect();
    let term_names = (0..g.terminals.len()).map(|i| if i == 0 { "end of input" } else { lstr(g.terminals[i].shown()) }).collect();
    let repairs = crate::backend::repair_tables(c, g);
    let mut layout = crate::backend::layout::parse_layout(c, g, v);
    layout.widen();
    let kernels = leak(layout.kernels().into_iter().map(leak).collect());
    let errors = layout.errors.iter();
    let errors = errors.map(|e| TyErrInfo { expects: e.expects, ctx: lstr(&e.ctx), bracket: e.bracket as i32 }).collect();
    Shared {
        act_cells: leak(layout.act.bytes()),
        goto_cells: leak(layout.goto.bytes()),
        kernels,
        errors: leak(errors),
        cats: leak(layout.cats.bytes()),
        cat_names: leak(layout.cat_names.iter().map(|x| lstr(x)).collect()),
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
    };
    ParseTables(Box::leak(Box::new(tables)))
}

/// The lexers, as `backend::rust` writes them (`lexer`).
pub fn lex_tables(c: &Checked, convert: &'static ConvertImpl) -> Vec<LexTables> {
    let mut l = crate::backend::layout::lex_layout(c);
    l.widen();
    let (class, trans, accept) = (leak(l.class.bytes()), leak(l.trans.bytes()), leak(l.accept.bytes()));
    let convert: TyConvertFn = Box::leak(Box::new(hr_convert(move |k, s, loc, _x| convert(k, s, loc).map(|r| r.map(TyV::new)))));
    let table = |&start: &usize| TyLexTables { byte_class: TyNums::new(class), num_classes: l.num_classes, trans: TyNums::new(trans), accept: TyNums::new(accept), start, convert };
    l.starts.iter().map(|s| LexTables(Box::leak(Box::new(table(s))))).collect()
}

pub fn tokenize(l: LexTables, text: &str) -> Vec<Token<'_>> {
    ty_lexer_new(l.0, text, TY_CX).collect()
}

/// Reductions per token that a GLR parser may make, unless `glr_limit` says otherwise
pub const GLR_LIMIT: usize = TY_GLR_LIMIT;

/// Parse, going on after errors, up to `max_errors` of them (0: the default): the value, if there is
/// one, and the errors. `glr_limit`: with `#[glr]`, reductions per token (0: no limit).
pub fn run(t: ParseTables, glr_limit: Option<usize>, state: usize, tokens: Vec<Token<'_>>, max_errors: usize) -> (Option<Value>, Vec<SyntaxError>) {
    let (v, errors) = match glr_limit {
        Some(limit) => ty_glr_run(t.0, state, tokens.into_iter(), limit, TY_CX),
        None => ty_run(t.0, state, tokens.into_iter(), max_errors, TY_CX),
    };
    (v.map(|v| v.0), errors)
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
