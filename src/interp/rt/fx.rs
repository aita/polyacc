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
    /// A guard or an action raised the error being handled: no repair helps
    raised: bool,
    /// The guards evaluated in the last step
    pub tried: Vec<Tried>,
}

fn frame<'a>(state: usize, value: TyV<'a>, states: &Value, loc: Loc, below: Option<Rc<TyFrame<'a>>>) -> Rc<TyFrame<'a>> {
    Rc::new(TyFrame { state, value: TyV(value.0, Some(states.clone()), std::marker::PhantomData), loc, void: false, below })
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
        Machine { fx, steps: &fx.steps[table], cp, decided: false, before: None, raised: false, tried: vec![] }
    }

    /// Feed the next token (at `InputNeeded`).
    pub fn offer(&mut self, tok: Token<'a>) {
        self.offer_as(tok, false);
    }

    /// `plain`: whatever its guards say, as a token that a repair inserts
    fn offer_as(&mut self, tok: Token<'a>, plain: bool) {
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
        if let Some(production) = ty_reducing(&env) {
            return Checkpoint::AboutToReduce { env, production };
        }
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
                        if y.probe && ty_feed(t, env.top.clone(), y.terminal, usize::MAX).is_none() {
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
                                let info = SyntaxError { loc: e.loc, message: e.message, expected: vec![], found: String::new() };
                                self.raised = true;
                                return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, reduce: None, consume: false });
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
            return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, reduce: None, consume: false });
        }
        let last = env.errors.as_ref().map(|e| e.info.clone()).unwrap_or(info);
        Checkpoint::HandlingError(HandlingError { env, error: None, info: last, pop: 0, reduce: None, consume: false })
    }

    /// The frame a shift adds keeps the current states.
    fn with_states(&self, cp: Checkpoint<'a>) -> Checkpoint<'a> {
        let Checkpoint::Shifting { before, mut after } = cp else { return cp };
        let f = &after.top;
        let value = TyV(f.value.0.clone(), Some(self.fx.states()), std::marker::PhantomData);
        after.top = Rc::new(TyFrame { state: f.state, value, loc: f.loc, void: f.void, below: f.below.clone() });
        Checkpoint::Shifting { before, after }
    }

    fn shifted(&mut self) {
        let cp = std::mem::replace(&mut self.cp, Checkpoint::Rejected { error: SyntaxError { loc: NO_LOC, message: String::new(), expected: vec![], found: String::new() }, errors: vec![] });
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
                    let info = SyntaxError { loc: e.loc, message: e.message, expected: vec![], found: String::new() };
                    let pop = env.tables.prods[production].1;
                    self.raised = true;
                    self.cp = Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop, reduce: Some(production), consume: false });
                }
            },
            Checkpoint::HandlingError(mut h) => {
                self.raised = false;
                // The token is classified anew in the state it is taken in, if it is kept
                self.unread(&mut h.env);
                let mut top = h.env.top.clone();
                for _ in 0..h.pop {
                    top = top.below.clone().unwrap();
                }
                self.fx.restore(&top);
                if let Some(env) = ty_close(&h) {
                    self.fx.restore(&env.top);
                    self.cp = self.decide(env);
                    return;
                }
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

/// Parse, and go on after errors, as `ty_run`
pub fn run<'a>(mut m: Machine<'_, 'a>, tokens: Vec<Token<'a>>, max: usize) -> (Option<Value>, Vec<SyntaxError>) {
    let max = if max == 0 { TY_MAX_ERRORS } else { max };
    let mut it = tokens.into_iter();
    let mut last: Option<Token<'a>> = None;
    let mut next = move || {
        let tok = it.next().unwrap_or_else(|| ty_end(last.as_ref()));
        last = Some(tok.clone());
        tok
    };
    let mut pending: VecDeque<TyInsert<'a>> = Default::default();
    let mut buf: VecDeque<Token<'a>> = Default::default();
    // The token after a repair is not repaired again: an action may fail there, or a guard say otherwise
    // than the search, which takes a token through any reading, and the parser would find the same
    // repair for ever. So this counts the tokens offered since the last repair.
    let mut since = 2;
    let mut void = false;
    let mut lost = false;
    loop {
        if let Some(errors) = ty_full(&m.cp, max) {
            return (None, errors);
        }
        match &m.cp {
            Checkpoint::InputNeeded(env) => match pending.pop_front() {
                Some(TyInsert { nt: Some(nt), tok }) => {
                    let mut e = env.clone();
                    let states = m.fx.states();
                    e.top = frame(e.tables.goto(e.top.state, nt), tok.value, &states, tok.loc, Some(env.top.clone()));
                    m.cp = m.decide(e);
                }
                Some(TyInsert { nt: None, tok }) => {
                    void = lost;
                    m.offer_as(tok, true);
                }
                None => {
                    since += 1;
                    let tok = buf.pop_front().unwrap_or_else(&mut next);
                    m.offer(tok);
                }
            },
            Checkpoint::Shifting { after, .. } if void => {
                void = false;
                let mut e = after.clone();
                let f = &e.top;
                e.top = Rc::new(TyFrame { state: f.state, value: f.value.clone(), loc: f.loc, void: true, below: f.below.clone() });
                m.decided = false;
                m.cp = m.decide(e);
            }
            Checkpoint::HandlingError(h) => {
                let t = h.env.tables;
                let may = !t.repair_terms.is_empty() && !h.consume && since >= 2 && pending.is_empty() && !m.raised;
                let mut h = h.clone();
                if may && t.repair {
                    m.unread(&mut h.env);
                    if let Some(env) = try_repair(m.fx, &h, true, &mut pending, &mut buf, &mut next) {
                        since = 0;
                        m.fx.restore(&env.top);
                        m.cp = Checkpoint::InputNeeded(env);
                        continue;
                    }
                }
                // Without the error symbol there is nothing to recover to, and what stays is this error
                if t.recovers || ty_close(&h).is_some() {
                    m.resume();
                    if !matches!(m.cp, Checkpoint::Rejected { .. }) {
                        continue;
                    }
                }
                lost = true;
                if let Some(p) = h.reduce {
                    // As if the action had not run
                    m.fx.restore(&h.env.top);
                    let mut e = ty_reduce_void(&h, p);
                    let f = &e.top;
                    let value = TyV(ty_unit().0, Some(m.fx.states()), std::marker::PhantomData);
                    e.top = Rc::new(TyFrame { state: f.state, value, loc: f.loc, void: true, below: f.below.clone() });
                    m.cp = m.decide(e);
                    continue;
                }
                let mut go_on = None;
                if h.consume {
                    go_on = Some(ty_leave_out(&h.env));
                } else if may {
                    m.unread(&mut h.env);
                    go_on = try_repair(m.fx, &h, false, &mut pending, &mut buf, &mut next);
                    since = 0;
                }
                m.cp = match go_on {
                    Some(env) => {
                        m.fx.restore(&env.top);
                        Checkpoint::InputNeeded(env)
                    }
                    None => ty_recover(&h),
                };
            }
            Checkpoint::Accepted { value, errors } => return ((!lost).then(|| value.0.clone()), ty_first(errors, max)),
            Checkpoint::Rejected { errors, .. } => return (None, ty_first(errors, max)),
            _ => m.resume(),
        }
    }
}

/// The error of a token that is read plainly: `ty_syntax_error`, whose guess at a missing token
/// takes the token plainly too. A hidden terminal is not among the expected tokens where its token
/// is: it adds nothing to "IDENT".
fn syntax_error(fx: &Fx, env: &Env<'_>) -> SyntaxError {
    let t = env.tables;
    let kinds = ty_expected(env);
    let mut named: Vec<usize> = Vec::new();
    for &k in &kinds {
        let covered = fx.base(k) != k && kinds.contains(&fx.base(k));
        // Rules with the same `#[name]` may have hidden terminals
        if !covered && !named.iter().any(|&x| t.term_names[x] == t.term_names[k]) {
            named.push(k);
        }
    }
    ty_syntax_error_of(env, &kinds, &named)
}

/// `TyRepairSearch`, where the tokens after the repair may be taken through any reading. A repair
/// inserts declared tokens only, and they are taken plainly.
struct Search<'t, 'a> {
    fx: &'t Fx,
    t: &'t TyParseTables,
    toks: &'t [Token<'a>],
    cands: Vec<i64>,
    budget: i64,
    best: Option<(usize, TyEdits)>,
}

impl<'a> Search<'_, 'a> {
    /// The token that the parser gets to from token i
    fn reach(&mut self, fr: Rc<TyFrame<'a>>, i: usize) -> usize {
        let (fx, n) = (self.fx, self.toks.len());
        let mut far = i;
        if i < n {
            for k in fx.readings(self.toks[i].kind) {
                far = far.max(match ty_repair_step(self.t, fr.clone(), k, &mut self.budget) {
                    (2, _) => i,
                    (1, _) => n,
                    (_, nf) => self.reach(nf, i + 1),
                });
                if far == n {
                    break;
                }
            }
        }
        far
    }

    fn check(&mut self, fr: Rc<TyFrame<'a>>, d: usize, seq: &[i64]) -> bool {
        let n = self.toks.len();
        let i = self.reach(fr, d);
        if i >= n.min(d + TY_REPAIR_CHECK) && self.best.as_ref().is_none_or(|b| i > b.0) {
            self.best = Some((i, (d, seq.to_vec())));
        }
        i == n
    }

    fn dfs(&mut self, fr: Rc<TyFrame<'a>>, n: usize, seq: &mut Vec<i64>, d: usize) -> bool {
        if n == 0 {
            return self.check(fr, d, seq);
        }
        for ci in 0..self.cands.len() {
            if self.budget <= 0 {
                return true;
            }
            let c = self.cands[ci];
            let nf = if c >= 0 {
                let (st, nf) = ty_repair_step(self.t, fr.clone(), c as usize, &mut self.budget);
                if st != 0 {
                    continue;
                }
                nf
            } else {
                self.budget -= 1;
                match self.t.goto_opt(fr.state, (-c - 1) as usize) {
                    None => continue,
                    Some(to) => ty_repair_frame(to, fr.clone()),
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

fn repair_search<'a>(fx: &Fx, t: &TyParseTables, keep: bool, top: &Rc<TyFrame<'a>>, toks: &[Token<'a>]) -> Option<TyEdits> {
    let cands = ty_repair_cands(t, keep);
    let mut s = Search { fx, t, toks, cands, budget: TY_REPAIR_BUDGET, best: None };
    for cost in 1..=TY_REPAIR_COST {
        for d in 0..=cost {
            if d > 0 && (d >= toks.len() || toks[d - 1].kind == 0) {
                break;
            }
            if s.dfs(top.clone(), cost - d, &mut Vec::new(), d) {
                return s.best.map(|b| b.1);
            }
        }
        if s.best.is_some() {
            break;
        }
    }
    s.best.map(|b| b.1)
}

/// `ty_try_repair`, with this module's search: the parser to go on with, which needs input
fn try_repair<'a>(fx: &Fx, h: &HandlingError<'a>, keep: bool, pending: &mut VecDeque<TyInsert<'a>>, buf: &mut VecDeque<Token<'a>>, next: &mut dyn FnMut() -> Token<'a>) -> Option<Env<'a>> {
    let e = &h.env;
    let t = e.tables;
    let la = e.lookahead.clone().unwrap();
    let mut toks = vec![la.clone()];
    while toks.len() < TY_REPAIR_TOKENS && toks.last().unwrap().kind != 0 {
        let k = toks.len() - 1;
        if k == buf.len() {
            buf.push_back(next());
        }
        if buf[k].kind == 1 {
            break;
        }
        toks.push(buf[k].clone());
    }
    let (d, seq) = repair_search(fx, t, keep, &e.top, &toks)?;
    let at = toks[d].loc.start;
    let loc = Loc { start: at, end: at };
    let mut inserted = Vec::new();
    for &c in &seq {
        if c >= 0 {
            let code = t.repair_terms[c as usize];
            let value = if code < 0 || !keep { ty_unit() } else { (t.prods[code as usize].2)(&[], &[], loc, e.cx).ok()? };
            inserted.push(TyInsert { nt: None, tok: Token { kind: c as usize, value, loc, text: "" } });
        } else {
            let nt = (-c - 1) as usize;
            let p = t.repair_nts.iter().find(|x| x.0 == nt).unwrap().1;
            let value = (t.prods[p].2)(&[], &[], loc, e.cx).ok()?;
            inserted.push(TyInsert { nt: Some(nt), tok: Token { kind: 0, value, loc, text: "" } });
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
        if keep {
            info.message = format!("{} (repaired by {})", info.message, how);
        }
        c.errors = ty_add_err(c.errors.take(), info);
    }
    if d > 0 {
        buf.drain(..d - 1);
    } else {
        buf.push_front(la);
    }
    pending.extend(inserted);
    c.lookahead = None;
    Some(c)
}
