//! The Rust backend's runtime (`backend/rust/runtime.rs`), built into polyacc. Its tables are
//! built at run time and leaked to get the `'static` lifetime the runtime expects, and actions
//! are closures that evaluate the spec's actions (see `super`). Everything else (lexing, LR
//! parsing, recovery, repairs, GLR, error messages) is the code the generated Rust parsers run.

#![allow(dead_code, unused_variables, unused_mut, clippy::all)]

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use crate::elab::{Checked, LexTarget, LexerInfo};
use crate::grammar::lalr::{Action, Tables};
use crate::grammar::Grammar;
use crate::grammar::FIRST_TOKEN;

pub trait Externs {}
pub struct NoExterns;
impl Externs for NoExterns {}
static NO_EXTERNS: NoExterns = NoExterns;

type TyActionFn = &'static dyn Fn(&[Value], &[Loc], Loc, &dyn Externs) -> TyResult<Value>;
type TyConvertFn = &'static dyn Fn(usize, &str, Loc, &dyn Externs) -> Option<TyResult<Value>>;

include!("../backend/rust/runtime.rs");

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

fn leak<T>(v: Vec<T>) -> &'static [T] {
    Box::leak(v.into_boxed_slice())
}

fn lstr(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

/// The parts of the tables that all configurations share
pub struct Shared {
    prods: &'static [(usize, usize, TyActionFn)],
    term_names: &'static [&'static str],
    prod_lhs: &'static [&'static str],
    prod_rhs: &'static [&'static [&'static str]],
    prefer: &'static [bool],
    nt_names: &'static [&'static str],
    repair_terms: &'static [i32],
    repair_nts: &'static [(usize, usize)],
}

pub fn shared(c: &Checked, g: &Grammar, actions: Vec<ActionImpl>) -> Shared {
    let prods = g
        .prods
        .iter()
        .zip(actions)
        .map(|(p, a)| {
            let f: TyActionFn = Box::leak(Box::new(move |v: &[Value], l: &[Loc], loc: Loc, _x: &dyn Externs| a(v, l, loc)));
            (p.lhs, p.rhs.len(), f)
        })
        .collect();
    let term_names = (0..g.terminals.len()).map(|i| if i == 0 { "end of input" } else { lstr(&g.terminals[i].name) }).collect();
    let (terms, nts) = crate::backend::repair_tables(c, g);
    Shared {
        prods: leak(prods),
        term_names: leak(term_names),
        prod_lhs: leak(g.prods.iter().map(|p| lstr(&g.nonterms[p.lhs].name)).collect()),
        prod_rhs: leak(g.prods.iter().map(|p| leak(p.rhs.iter().map(|&x| lstr(g.sym_name(x))).collect())).collect()),
        prefer: leak(g.prods.iter().map(|p| p.prefer).collect()),
        nt_names: leak(crate::backend::nonterm_names(c, g).iter().map(|x| lstr(x)).collect()),
        repair_terms: leak(terms.iter().map(|&x| x as i32).collect()),
        repair_nts: leak(nts),
    }
}

/// The tables of one configuration, as `backend::rust` writes them (`parse_tables`).
pub fn parse_tables(c: &Checked, g: &Grammar, t: &Tables, sh: &Shared) -> ParseTables {
    let code = |a: &Action| match a {
        Action::Shift(s) => *s as i32,
        Action::Accept => -1,
        Action::Reduce(p) => -(*p as i32) - 2,
    };
    let ei = crate::backend::error_info(c, g, t);
    let act = crate::backend::action_comb(g, t);
    let got = crate::backend::goto_comb(g, t);
    let extra = crate::backend::glr_extra(c, t).into_iter().map(|(k, codes)| (k, leak(codes.iter().map(|&x| x as i32).collect()))).collect();
    let tables = TyParseTables {
        action: leak(t.action.iter().map(|row| leak(row.iter().map(|(k, a)| (*k, code(a))).collect())).collect()),
        goto: leak(t.goto.iter().map(|row| leak(row.iter().map(|(n, s)| (*n, *s)).collect())).collect()),
        prods: sh.prods,
        term_names: sh.term_names,
        state_symbols: leak(
            t.states
                .iter()
                .map(|st| match st.kernel.iter().find(|&&(_, d)| d > 0) {
                    Some(&(p, d)) => lstr(g.sym_name(g.prods[p].rhs[d - 1])),
                    None => "",
                })
                .collect(),
        ),
        state_items: leak(t.states.iter().map(|st| leak(st.kernel.clone())).collect()),
        prod_lhs: sh.prod_lhs,
        prod_rhs: sh.prod_rhs,
        err_desc: leak(ei.desc.iter().map(|x| lstr(x)).collect()),
        err_single: leak(ei.single),
        err_ctx: leak(ei.ctx.iter().map(|x| lstr(x)).collect()),
        err_bracket: leak(ei.bracket.iter().map(|&x| x as i32).collect()),
        err_message: leak(ei.message.iter().enumerate().filter(|(_, m)| !m.is_empty()).map(|(s, m)| (s, lstr(m))).collect()),
        act_base: leak(act.base.iter().map(|&x| x as u32).collect()),
        act_check: leak(act.check.iter().map(|&x| x as i32).collect()),
        act_value: leak(act.value.iter().map(|&x| x as i32).collect()),
        goto_base: leak(got.base.iter().map(|&x| x as u32).collect()),
        goto_check: leak(got.check.iter().map(|&x| x as i32).collect()),
        goto_value: leak(got.value.iter().map(|&x| x as i32).collect()),
        extra: leak(extra),
        prefer: sh.prefer,
        nt_names: sh.nt_names,
        repair_terms: sh.repair_terms,
        repair_nts: sh.repair_nts,
    };
    ParseTables(Box::leak(Box::new(tables)))
}

/// A lexer, as `backend::rust` writes it (`lexer_tables`).
pub fn lex_tables(l: &LexerInfo, convert: &'static ConvertImpl) -> LexTables {
    let d = &l.dfa;
    let trans = d.trans.iter().flat_map(|row| row.iter().map(|t| t.map(|t| t as i32).unwrap_or(-1))).collect();
    let accept = d
        .accept
        .iter()
        .map(|a| match a.map(|p| l.targets[p]) {
            None => -1,
            Some(LexTarget::Skip(_)) => -2,
            Some(LexTarget::Token(k)) => (k + FIRST_TOKEN) as i32,
        })
        .collect();
    let convert: TyConvertFn = Box::leak(Box::new(move |k: usize, s: &str, loc: Loc, _x: &dyn Externs| convert(k, s, loc)));
    LexTables(Box::leak(Box::new(TyLexTables { byte_class: leak(d.byte_class.clone()), num_classes: d.num_classes, trans: leak(trans), accept: leak(accept), convert })))
}

pub fn tokenize(l: LexTables, text: &str) -> Vec<Token> {
    ty_lex(l.0, text, &NO_EXTERNS)
}

/// Parse, stopping at the first error.
pub fn run(t: ParseTables, glr: bool, state: usize, tokens: Vec<Token>) -> Result<Value, SyntaxError> {
    if glr {
        ty_glr_run(t.0, state, tokens, &NO_EXTERNS)
    } else {
        ty_run(t.0, state, tokens, &NO_EXTERNS)
    }
}

/// Parse with error recovery: (value, errors, accepted).
pub fn run_recover(t: ParseTables, glr: bool, state: usize, tokens: Vec<Token>) -> (Option<Value>, Vec<SyntaxError>, bool) {
    if glr {
        ty_glr_run_recover(t.0, state, tokens, &NO_EXTERNS)
    } else {
        ty_run_recover(t.0, state, tokens, &NO_EXTERNS)
    }
}

/// The checkpoint API, for tracing.
pub fn start(t: ParseTables, state: usize) -> Checkpoint<'static> {
    ty_start(t.0, state, &NO_EXTERNS)
}

pub fn value<T: 'static>(v: T) -> Value {
    ty_val(v)
}

pub fn unit() -> Value {
    ty_unit()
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
