//! Parsing with effects and guarded terminals (DESIGN §3.6, §3.8), on the steps of the Rust
//! runtime. The generated parsers do not have this yet; docs/IR.md describes it for backends.
//!
//! The *current states* of the handlers are in a cell, which operations read and write. Every
//! frame keeps the states as they were after its shift or reduction (`TyV::1`), and recovery
//! puts the states of the frame left on top back in the cell.

use super::*;
use crate::grammar::classify::Step;
use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

/// The guard of a hidden terminal, on the token's value and location
pub type GuardImpl = Box<dyn Fn(usize, &Value, Loc) -> Result<bool, ActionError>>;

/// What parsing a spec with effects or guards needs besides the tables
pub struct Fx {
    /// The current states of the handlers
    pub current: Rc<RefCell<Value>>,
    pub guard: GuardImpl,
    /// The token of each hidden terminal (None for the other terminals)
    pub base: Vec<Option<usize>>,
    /// `grammar::lalr::Tables::steps` of each table
    pub steps: Vec<Vec<BTreeMap<usize, Step>>>,
}

/// A guard that was evaluated: its hidden terminal and its value
pub type Tried = (usize, bool);

/// A parser: a checkpoint, and what the runtime's `Env` does not hold
pub struct Machine<'f, 'a> {
    fx: &'f Fx,
    steps: &'f [BTreeMap<usize, Step>],
    pub cp: Checkpoint<'a>,
    /// The lookahead's reading is decided
    decided: bool,
    /// The parser as it was before the first reduction made only because guarded readings of the
    /// lookahead make it (the plain token would have been an error): if it turns out to be plain,
    /// the message is about this state
    before: Option<Env<'a>>,
    /// A guard raised the error being handled: no repair helps
    guard_failed: bool,
    /// The guards evaluated in the last step
    pub tried: Vec<Tried>,
}

fn frame<'a>(state: usize, value: TyV<'a>, states: &Value, loc: Loc, below: Option<Rc<TyFrame<'a>>>) -> Rc<TyFrame<'a>> {
    Rc::new(TyFrame { state, value: TyV(value.0, Some(states.clone()), std::marker::PhantomData), loc, below })
}

impl Fx {
    /// For a spec without effects and guards: the machine is then the runtime's parser
    pub fn none(tables: usize) -> Fx {
        let steps = |_| vec![];
        Fx { current: Rc::new(RefCell::new(Rc::new(()))), guard: Box::new(|_, _, _| Ok(false)), base: vec![], steps: (0..tables).map(steps).collect() }
    }

    fn base(&self, kind: usize) -> usize {
        self.base.get(kind).copied().flatten().unwrap_or(kind)
    }

    fn states(&self) -> Value {
        self.current.borrow().clone()
    }

    /// Go back to the states of a frame
    fn restore(&self, f: &TyFrame<'_>) {
        if let Some(s) = &f.value.1 {
            *self.current.borrow_mut() = s.clone();
        }
    }

    /// The terminals a token may be read as: itself, then its hidden terminals
    fn readings(&self, kind: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(kind).chain((0..self.base.len()).filter(move |&h| self.base[h] == Some(kind)))
    }
}

impl<'f, 'a> Machine<'f, 'a> {
    /// `table` is the table's number, `state` the start state
    pub fn new(fx: &'f Fx, table: usize, t: ParseTables, state: usize, initial: Value) -> Self {
        *fx.current.borrow_mut() = initial.clone();
        let mut cp = ty_start(t.0, state, TY_CX);
        if let Checkpoint::InputNeeded(env) = &mut cp {
            env.top = frame(state, ty_unit(), &initial, NO_LOC, None);
        }
        Machine { fx, steps: &fx.steps[table], cp, decided: false, before: None, guard_failed: false, tried: vec![] }
    }

    /// Feed the next token (at `InputNeeded`).
    pub fn offer(&mut self, tok: TyToken<'a>) {
        self.offer_as(tok, false);
    }

    /// `plain`: whatever its guards say, as a token that a repair inserts
    fn offer_as(&mut self, tok: TyToken<'a>, plain: bool) {
        self.tried.clear();
        if tok.kind == 1 {
            self.cp = self.cp.offer(tok);
            self.shifted();
            return;
        }
        let Checkpoint::InputNeeded(env) = &self.cp else { panic!("offer: the parser does not need input") };
        let mut e = env.clone();
        e.lookahead = Some(tok);
        self.decided = plain;
        self.before = None;
        self.cp = self.decide(e);
    }

    /// The step the lookahead leads to, as `ty_decide`, after picking the lookahead's reading.
    fn decide(&mut self, mut env: Env<'a>) -> Checkpoint<'a> {
        let Some(la) = env.lookahead.clone() else { return Checkpoint::InputNeeded(env) };
        let t = env.tables;
        if !self.decided {
            match self.steps.get(env.top.state).and_then(|s| s.get(&la.kind)) {
                // Whichever way the token is taken: its effects come before the guards
                Some(Step::Reduce(p)) => {
                    if self.before.is_none() && t.action(env.top.state, la.kind).is_none() {
                        self.before = Some(env.clone());
                    }
                    return Checkpoint::AboutToReduce { env, production: *p };
                }
                Some(Step::Guards(tries)) => {
                    for y in tries {
                        if y.probe && ty_feed(t, env.top.clone(), y.terminal).is_none() {
                            continue;
                        }
                        match (self.fx.guard)(y.terminal, &la.value.0, la.loc) {
                            Ok(true) => {
                                self.tried.push((y.terminal, true));
                                env.lookahead.as_mut().unwrap().kind = y.terminal;
                                break;
                            }
                            Ok(false) => self.tried.push((y.terminal, false)),
                            Err(e) => {
                                let info = SyntaxError { loc: e.loc, message: e.message, expected: Rc::from(vec![]), found: String::new() };
                                self.guard_failed = true;
                                return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, consume: false });
                            }
                        }
                    }
                }
                None => {}
            }
            self.decided = true;
        }
        let kind = env.lookahead.as_ref().unwrap().kind;
        if kind == 1 || t.action(env.top.state, kind).is_some() {
            let cp = ty_decide(env);
            return self.with_states(cp);
        }
        let info = syntax_error(self.fx, self.before.as_ref().filter(|_| self.fx.base(kind) == kind).unwrap_or(&env));
        if env.err_shifts == 0 {
            return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, consume: false });
        }
        let last = env.errors.as_ref().map(|e| e.info.clone()).unwrap_or(info);
        Checkpoint::HandlingError(HandlingError { env, error: None, info: last, pop: 0, consume: false })
    }

    /// The frame a shift adds keeps the current states.
    fn with_states(&self, cp: Checkpoint<'a>) -> Checkpoint<'a> {
        let Checkpoint::Shifting { before, mut after } = cp else { return cp };
        let f = &after.top;
        after.top = frame(f.state, f.value.clone(), &self.fx.states(), f.loc, f.below.clone());
        Checkpoint::Shifting { before, after }
    }

    fn shifted(&mut self) {
        let cp = std::mem::replace(&mut self.cp, Checkpoint::Rejected { error: SyntaxError { loc: NO_LOC, message: String::new(), expected: Rc::from(vec![]), found: String::new() }, errors: vec![] });
        self.cp = self.with_states(cp);
    }

    /// Continue (at `Shifting`, `AboutToReduce` and `HandlingError`), as `Checkpoint::resume`.
    pub fn resume(&mut self) {
        self.tried.clear();
        match self.cp.clone() {
            Checkpoint::Shifting { after, .. } => {
                if after.lookahead.is_none() {
                    self.decided = false;
                }
                self.cp = self.decide(after);
            }
            Checkpoint::AboutToReduce { env, production } => match ty_reduce(&env, production) {
                Ok(e) => self.cp = self.decide(e),
                Err(e) => {
                    let info = SyntaxError { loc: e.loc, message: e.message, expected: Rc::from(vec![]), found: String::new() };
                    let pop = env.tables.prods[production].1;
                    self.cp = Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop, consume: false });
                }
            },
            Checkpoint::HandlingError(mut h) => {
                self.guard_failed = false;
                // The token is classified anew in the state it is taken in, if it is kept
                self.unread(&mut h.env);
                let mut top = h.env.top.clone();
                for _ in 0..h.pop {
                    top = top.below.clone().unwrap();
                }
                self.fx.restore(&top);
                self.cp = ty_recover(&h);
                if let Checkpoint::Shifting { after, .. } = &self.cp {
                    self.fx.restore(after.top.below.as_ref().unwrap());
                }
                self.shifted();
            }
            _ => panic!("resume: nothing to resume"),
        }
    }

    fn unread(&mut self, env: &mut Env<'a>) {
        self.decided = false;
        self.before = None;
        if let Some(la) = &mut env.lookahead {
            la.kind = self.fx.base(la.kind);
        }
    }
}

/// Parse, stopping at the first error. The states at the end are the current ones.
pub fn run<'a>(mut m: Machine<'_, 'a>, tokens: Vec<Token<'a>>) -> Result<Value, SyntaxError> {
    let mut it = tokens.into_iter();
    loop {
        match &m.cp {
            Checkpoint::InputNeeded(_) => {
                let tok = it.next().expect("polyacc: token sequence must end with EOF");
                if tok.kind == 1 {
                    return Err(ty_token_error(&tok));
                }
                m.offer(tok);
            }
            Checkpoint::HandlingError(h) => return Err(h.error.clone().unwrap_or_else(|| h.info.clone())),
            Checkpoint::Accepted { value, .. } => return Ok(value.0.clone()),
            Checkpoint::Rejected { error, .. } => return Err(error.clone()),
            _ => m.resume(),
        }
    }
}

/// Parse with error recovery: (value, errors, accepted), as `ty_run_recover`.
pub fn run_recover<'a>(mut m: Machine<'_, 'a>, tokens: Vec<Token<'a>>) -> (Option<Value>, Vec<SyntaxError>, bool) {
    let mut it = tokens.into_iter();
    let mut last: Option<TyToken<'a>> = None;
    let mut next = move || {
        let tok = it.next().or_else(|| last.clone()).expect("polyacc: token sequence must end with EOF");
        last = Some(tok.clone());
        tok
    };
    let mut pending: VecDeque<TyInsert<'a>> = Default::default();
    let mut buf: VecDeque<TyToken<'a>> = Default::default();
    // Where the first token after the last repair is. The search takes a token through any reading,
    // and a guard may then say otherwise: an error at that very token is not repaired again, but
    // recovered from, which makes progress
    let mut repaired: Option<usize> = None;
    loop {
        match &m.cp {
            Checkpoint::InputNeeded(env) => match pending.pop_front() {
                Some(TyInsert { nt: Some(nt), tok }) => {
                    let mut e = env.clone();
                    let states = m.fx.states();
                    e.top = frame(e.tables.goto(e.top.state, nt), tok.value, &states, tok.loc, Some(env.top.clone()));
                    m.cp = Checkpoint::InputNeeded(e);
                }
                Some(TyInsert { nt: None, tok }) => {
                    m.offer_as(tok, true);
                }
                None => {
                    let tok = buf.pop_front().unwrap_or_else(&mut next);
                    m.offer(tok);
                }
            },
            Checkpoint::HandlingError(h) => {
                let at = h.env.lookahead.as_ref().map(|la| la.loc.start.offset);
                let may = !h.env.tables.repair_terms.is_empty() && h.pop == 0 && !h.consume && pending.is_empty() && !m.guard_failed && at != repaired;
                let mut h = h.clone();
                let repair = may.then(|| {
                    m.unread(&mut h.env);
                    try_repair(m.fx, &h, &mut pending, &mut buf, &mut next)
                });
                match repair.flatten() {
                    Some((env, kept)) => {
                        repaired = Some(kept);
                        m.fx.restore(&env.top);
                        m.cp = Checkpoint::InputNeeded(env);
                    }
                    None => m.resume(),
                }
            }
            Checkpoint::Accepted { value, errors } => return (Some(value.0.clone()), errors.clone(), true),
            Checkpoint::Rejected { errors, .. } => return (None, errors.clone(), false),
            _ => m.resume(),
        }
    }
}

/// The error of a token that is read plainly: `ty_syntax_error`, whose guess at a missing token
/// takes the token plainly too. A hidden terminal is not among the expected tokens where its token
/// is: it adds nothing to "IDENT".
fn syntax_error(fx: &Fx, env: &Env<'_>) -> SyntaxError {
    let mut e = ty_syntax_error(env);
    let t = env.tables;
    let mut names: Vec<String> = Vec::new();
    for (k, _) in t.actions(env.top.state).filter(|&(k, _)| k != 1) {
        let covered = fx.base(k) != k && t.action(env.top.state, fx.base(k)).is_some();
        let name = t.term_names[k].to_string();
        // Rules with the same `#[name]` may have hidden terminals
        if !covered && !names.contains(&name) {
            names.push(name);
        }
    }
    e.expected = Rc::from(names);
    e
}

/// `TyRepairSearch`, where the tokens after the repair may be taken through any reading. A repair
/// inserts declared tokens only, and they are taken plainly.
struct Search<'t, 'a> {
    fx: &'t Fx,
    t: &'t TyParseTables,
    toks: &'t [TyToken<'a>],
    cands: Vec<i64>,
    budget: i64,
}

impl Search<'_, '_> {
    /// Whether tokens i..end can be taken
    fn check(&mut self, fr: Rc<TyRFrame>, i: usize, end: usize) -> bool {
        if i == end {
            return true;
        }
        let fx = self.fx;
        fx.readings(self.toks[i].kind).any(|k| {
            self.budget -= 1;
            match ty_repair_step(self.t, fr.clone(), k) {
                (2, _) => false,
                (1, _) => true,
                (_, nf) => self.check(nf, i + 1, end),
            }
        })
    }

    fn dfs(&mut self, fr: Rc<TyRFrame>, n: usize, seq: &mut Vec<i64>, d: usize) -> bool {
        if n == 0 {
            return self.check(fr, d, (d + TY_REPAIR_CHECK).min(self.toks.len()));
        }
        for ci in 0..self.cands.len() {
            if self.budget <= 0 {
                return false;
            }
            self.budget -= 1;
            let c = self.cands[ci];
            let nf = if c >= 0 {
                let (st, nf) = ty_repair_step(self.t, fr.clone(), c as usize);
                if st != 0 {
                    continue;
                }
                nf
            } else {
                match self.t.goto_opt(fr.state, (-c - 1) as usize) {
                    None => continue,
                    Some(to) => Rc::new(TyRFrame { state: to, below: Some(fr.clone()) }),
                }
            };
            seq.push(c);
            if self.dfs(nf, n - 1, seq, d) {
                return true;
            }
            seq.pop();
        }
        false
    }
}

fn repair_search(fx: &Fx, t: &TyParseTables, top: Rc<TyRFrame>, toks: &[TyToken<'_>]) -> Option<(usize, Vec<i64>)> {
    let mut cands: Vec<i64> = t.repair_nts.iter().map(|&(n, _)| -(n as i64) - 1).collect();
    cands.extend((2..t.repair_terms.len()).filter(|&k| t.repair_terms[k] != -1).map(|k| k as i64));
    let mut s = Search { fx, t, toks, cands, budget: TY_REPAIR_BUDGET };
    for cost in 1..=TY_REPAIR_COST {
        for d in 0..=cost {
            if d > 0 && (d >= toks.len() || toks[d - 1].kind == 0) {
                break;
            }
            let mut seq = Vec::new();
            if s.dfs(top.clone(), cost - d, &mut seq, d) {
                return Some((d, seq));
            }
            if s.budget <= 0 {
                return None;
            }
        }
    }
    None
}

/// `ty_try_repair`, with this module's search: the parser to go on with, which needs input, and the offset
/// of the first token after the repair
fn try_repair<'a>(fx: &Fx, h: &HandlingError<'a>, pending: &mut VecDeque<TyInsert<'a>>, buf: &mut VecDeque<TyToken<'a>>, next: &mut dyn FnMut() -> TyToken<'a>) -> Option<(Env<'a>, usize)> {
    let e = &h.env;
    let t = e.tables;
    let la = e.lookahead.clone().unwrap();
    let mut toks = vec![la.clone()];
    while toks.len() < TY_REPAIR_COST + TY_REPAIR_CHECK && toks.last().unwrap().kind != 0 {
        let k = toks.len() - 1;
        if k == buf.len() {
            buf.push_back(next());
        }
        if buf[k].kind == 1 {
            break;
        }
        toks.push(buf[k].clone());
    }
    let mut states = Vec::new();
    let mut f = Some(e.top.clone());
    while let Some(fr) = f {
        states.push(fr.state);
        f = fr.below.clone();
    }
    let mut top: Option<Rc<TyRFrame>> = None;
    for &s in states.iter().rev() {
        top = Some(Rc::new(TyRFrame { state: s, below: top }));
    }
    let (d, seq) = repair_search(fx, t, top.unwrap(), &toks)?;
    let at = toks[d].loc.start;
    let loc = Loc { start: at, end: at };
    let mut inserted = Vec::new();
    for &c in &seq {
        if c >= 0 {
            let code = t.repair_terms[c as usize];
            let value = if code == -2 { ty_unit() } else { (t.prods[code as usize].2)(&[], &[], loc, e.cx).ok()? };
            inserted.push(TyInsert { nt: None, tok: TyToken { kind: c as usize, value, loc, text: "" } });
        } else {
            let nt = (-c - 1) as usize;
            let p = t.repair_nts.iter().find(|x| x.0 == nt).unwrap().1;
            let value = (t.prods[p].2)(&[], &[], loc, e.cx).ok()?;
            inserted.push(TyInsert { nt: Some(nt), tok: TyToken { kind: 0, value, loc, text: "" } });
        }
    }
    let names: Vec<&str> = seq.iter().map(|&c| if c >= 0 { t.term_names[c as usize] } else { t.nt_names[(-c - 1) as usize] }).collect();
    let deleted: Vec<&str> = toks[..d].iter().map(|tok| t.term_names[tok.kind]).collect();
    let how = if deleted.is_empty() {
        format!("inserting {}", names.join(" "))
    } else if names.is_empty() {
        format!("deleting {}", deleted.join(" "))
    } else {
        format!("replacing {} with {}", deleted.join(" "), names.join(" "))
    };
    let mut c = e.clone();
    if let Some(err) = &h.error {
        let mut info = err.clone();
        info.message = format!("{} (repaired by {})", info.message, how);
        c.errors = Some(Rc::new(TyErrList { info, rest: c.errors.clone() }));
    }
    if d > 0 {
        buf.drain(..d - 1);
    } else {
        buf.push_front(la);
    }
    pending.extend(inserted);
    c.lookahead = None;
    Some((c, at.offset))
}
