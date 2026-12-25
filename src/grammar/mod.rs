//! Grammar intermediate representation (language-independent).
//!
//! Builds a flat grammar from a checked spec, expanding EBNF sugar and `#[inline]`.
//! The LR(1) tables are built in `lalr`, with `ielr` to split states.

pub mod chains;
pub mod classify;
pub mod cycles;
pub mod counterexample;
pub mod dialects;
pub mod errors;
pub mod dot;
pub mod ielr;
pub mod lalr;
#[cfg(test)]
mod table_tests;

use crate::ast::{Assoc, BinOp};
use crate::elab::texpr::{Callee, TExpr, TExprKind};
use crate::elab::types::{Builtin, Ty};
use crate::elab::features::When;
use crate::elab::{Checked, Macro, PrecSym, Sym};
use crate::span::Span;
use std::collections::HashMap;

/// Terminal numbers: 0 = EOF, 1 = error, 2.. = tokens (index into `Checked::tokens` + 2)
pub const T_EOF: usize = 0;
pub const T_ERROR: usize = 1;
pub const FIRST_TOKEN: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GSym {
    T(usize),
    N(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum NontermKind {
    /// User rule
    Rule(usize),
    /// Expansion of `option(X)` / `list(X)` etc. (value has type `ty`)
    Macro(Macro, Vec<GSym>),
    /// Partially built list (reversed linked list). Element type is `elem`
    Builder { elem: Ty },
    /// Augmented-grammar symbol `S' -> rule EOF` for each start symbol
    Start(usize),
}

#[derive(Clone, Debug)]
pub struct Nonterm {
    pub name: String,
    pub ty: Ty,
    pub kind: NontermKind,
}

/// Where an action's right-hand-side slot comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum SlotSrc {
    /// Position in the expanded right-hand side
    Rhs(usize),
    /// Result of an `#[inline]` rule's action
    Inline(Box<UserAction>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UserAction {
    pub rule: usize,
    pub alt: usize,
    /// Each slot of the original alternative's right-hand side
    pub slots: Vec<SlotSrc>,
    /// Range `[lo, hi)` of the expanded right-hand side covered by this action (for `$loc`)
    pub range: (usize, usize),
}

impl UserAction {
    fn shift(&mut self, off: usize) {
        self.range.0 += off;
        self.range.1 += off;
        for s in &mut self.slots {
            match s {
                SlotSrc::Rhs(i) => *i += off,
                SlotSrc::Inline(u) => u.shift(off),
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ProdAction {
    User(UserAction),
    /// `S' -> rule EOF`
    Accept,
    /// `option(X) -> ε`
    OptNone,
    /// `option(X) -> X`
    OptSome,
    /// `list(X) -> ε` (empty case of separated_list)
    ListEmpty,
    /// `list(X) -> B` : finalize the reversed linked list
    ListFreeze,
    /// `separated_list(S, X) -> separated_nonempty_list(S, X)`
    Identity,
    /// `B -> ε`
    BuilderNil,
    /// `B -> X`
    BuilderSingle,
    /// `B -> B X` / `B -> B S X`: (list position, element position)
    BuilderCons { list: usize, elem: usize },
}

/// The precedence of a token, or of an alternative
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Prec {
    /// The `precedence` declaration: levels of different ones say nothing about each other
    pub group: usize,
    /// Higher is tighter; an index of `Grammar::prec_levels`
    pub level: usize,
    pub assoc: Assoc,
}

/// What precedences choose when an alternative is complete and the next token could be read, too
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Winner {
    Reduce,
    Shift,
    /// `nonassoc`: the token is an error
    Neither,
}

impl Prec {
    fn of(l: &crate::elab::PrecLevel, level: usize) -> Prec {
        Prec { group: l.group, level, assoc: l.assoc }
    }

    /// The precedence of the alternative against that of the token. `None`: one has none, or they
    /// are in different declarations, so there is a conflict.
    pub fn winner(alternative: Option<Prec>, token: Option<Prec>) -> Option<Winner> {
        let (a, t) = (alternative?, token?);
        (a.group == t.group).then(|| match a.level.cmp(&t.level) {
            std::cmp::Ordering::Greater => Winner::Reduce,
            std::cmp::Ordering::Less => Winner::Shift,
            std::cmp::Ordering::Equal => match t.assoc {
                Assoc::Left => Winner::Reduce,
                Assoc::Right => Winner::Shift,
                Assoc::Nonassoc => Winner::Neither,
            },
        })
    }
}

#[derive(Clone, Debug)]
pub struct Production {
    pub lhs: usize,
    pub rhs: Vec<GSym>,
    pub action: ProdAction,
    /// Precedence used for conflict resolution
    pub prec: Option<Prec>,
    /// `#[when(...)]` of the rule and alternatives this production comes from
    pub when: Option<When>,
    /// What needs `when`, if it has a name: the alternative's `#[name]`, or that of a rule with `#[when]`
    pub construct: Option<String>,
    /// `#[prefer]` on the alternative (or an `#[inline]` alternative) this production comes from
    pub prefer: bool,
    /// An empty production whose action only makes a value: nobody sees when the parser reduces it
    pub idle: bool,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub struct Terminal {
    pub name: String,
    pub ty: Ty,
    pub has_value: bool,
    pub prec: Option<Prec>,
    /// `#[when(...)]` of the token: elsewhere the lexer never produces it
    pub when: Option<When>,
    /// How syntax errors name it, if not `name`: a hidden terminal's rule may have a `#[name]`
    pub display: Option<String>,
    /// A hidden terminal, which stands for a guarded occurrence of a token: the terminal of that
    /// token, and the guard (index into `Checked::guards`). The lexer never produces it.
    pub guarded: Option<(usize, usize)>,
}

impl Terminal {
    pub fn shown(&self) -> &str {
        self.display.as_ref().unwrap_or(&self.name)
    }
}

#[derive(Clone, Debug)]
pub struct Grammar {
    pub terminals: Vec<Terminal>,
    pub nonterms: Vec<Nonterm>,
    pub prods: Vec<Production>,
    /// (start rule, augmented symbol) pairs
    pub starts: Vec<(usize, usize)>,
    /// Productions of each nonterminal
    pub prods_of: Vec<Vec<usize>>,
    /// With `#[repair]`: the symbols a repair may insert that need a value (`#[missing]`), with the
    /// production whose action computes it. Those productions are unreachable, so in no state.
    pub missing: Vec<(GSym, usize)>,
    /// Where the levels are, and the names of their declarations
    pub prec_levels: Vec<(Span, Option<String>)>,
}

impl Grammar {
    pub fn sym_name(&self, s: GSym) -> &str {
        match s {
            GSym::T(t) => &self.terminals[t].name,
            GSym::N(n) => &self.nonterms[n].name,
        }
    }

    pub fn show_prod(&self, p: usize, dot: Option<usize>) -> String {
        let pr = &self.prods[p];
        let mut s = format!("{} ->", self.nonterms[pr.lhs].name);
        for (i, x) in pr.rhs.iter().enumerate() {
            if dot == Some(i) {
                s.push_str(" .");
            }
            s.push(' ');
            s.push_str(self.sym_name(*x));
        }
        if dot == Some(pr.rhs.len()) {
            s.push_str(" .");
        }
        if pr.rhs.is_empty() && dot.is_none() {
            s.push_str(" ε");
        }
        s
    }
}

impl Grammar {
    /// The grammar of one configuration: productions whose `#[when]` fails are dropped, then those that
    /// use a nonterminal left without a finite derivation. Symbol and production numbers are unchanged;
    /// only `prods_of` shrinks.
    pub fn restrict(&self, config: &[usize]) -> Grammar {
        // A production is left out with its own condition, or with that of a token it uses
        let token_on: Vec<bool> = self.terminals.iter().map(|t| t.when.as_ref().is_none_or(|w| w.eval(config))).collect();
        let enabled: Vec<bool> = self
            .prods
            .iter()
            .map(|p| p.when.as_ref().is_none_or(|w| w.eval(config)) && p.rhs.iter().all(|x| !matches!(x, GSym::T(t) if !token_on[*t])))
            .collect();
        let mut productive = vec![false; self.nonterms.len()];
        loop {
            let mut changed = false;
            for (i, p) in self.prods.iter().enumerate() {
                if enabled[i] && !productive[p.lhs] && p.rhs.iter().all(|x| matches!(x, GSym::T(_)) || matches!(x, GSym::N(n) if productive[*n])) {
                    productive[p.lhs] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut g = self.clone();
        for ps in &mut g.prods_of {
            ps.retain(|&p| enabled[p] && self.prods[p].rhs.iter().all(|x| matches!(x, GSym::T(_)) || matches!(x, GSym::N(n) if productive[*n])));
        }
        g
    }

    /// Productions present in this grammar (all of them unless it was restricted)
    pub fn live_prods(&self) -> impl Iterator<Item = usize> + '_ {
        self.prods_of.iter().flatten().copied()
    }
}

impl Grammar {
    /// Nonterminals that can derive themselves (A =>+ A), with the production that starts such a cycle.
    /// A GLR parser would build infinitely many readings for them.
    pub fn cycles(&self) -> Vec<(usize, usize)> {
        let nul = lalr::nullable(self);
        // unit[a]: nonterminals b with a production a -> x b y where x and y can be empty
        let n = self.nonterms.len();
        let mut unit: Vec<Vec<(usize, usize)>> = vec![vec![]; n];
        for (p, pr) in self.prods.iter().enumerate() {
            for (i, s) in pr.rhs.iter().enumerate() {
                if let GSym::N(b) = *s {
                    let empty = |x: &GSym| matches!(x, GSym::N(m) if nul[*m]);
                    if pr.rhs[..i].iter().all(empty) && pr.rhs[i + 1..].iter().all(empty) {
                        unit[pr.lhs].push((b, p));
                    }
                }
            }
        }
        let mut out = Vec::new();
        for a in 0..n {
            // Search from a's unit successors for a
            let mut seen = vec![false; n];
            let mut stack: Vec<usize> = unit[a].iter().map(|&(b, _)| b).collect();
            let mut found = false;
            while let Some(b) = stack.pop() {
                if b == a {
                    found = true;
                    break;
                }
                if !seen[b] {
                    seen[b] = true;
                    stack.extend(unit[b].iter().map(|&(c, _)| c));
                }
            }
            if found {
                out.push((a, unit[a][0].1));
            }
        }
        out
    }
}

/// The grammar and table of each distinct configuration.
pub struct Variants {
    /// Restricted grammar and LR(1) table; configurations with the same productions share one
    pub tables: Vec<(Grammar, lalr::Tables)>,
    /// Configuration number -> index into `tables`
    pub by_config: Vec<usize>,
    /// Every configuration (feature values), by number
    pub configs: Vec<Vec<usize>>,
}

/// Build the table of every configuration. Fails if a start rule matches nothing in some configuration.
pub fn variants(c: &Checked, g: &Grammar) -> Result<Variants, Vec<crate::diag::Diagnostic>> {
    use crate::elab::features::describe_set;
    let configs = crate::elab::features::configs(&c.features);
    let mut tables: Vec<(Grammar, lalr::Tables)> = Vec::new();
    let mut by_config = Vec::new();
    let mut empty = vec![vec![false; configs.len()]; g.starts.len()];
    for (k, cfg) in configs.iter().enumerate() {
        let r = g.restrict(cfg);
        let mut ok = true;
        for (i, &(_, s)) in r.starts.iter().enumerate() {
            if r.prods_of[s].is_empty() {
                empty[i][k] = true;
                ok = false;
            }
        }
        if !ok {
            by_config.push(usize::MAX);
            continue;
        }
        match tables.iter().position(|(h, _)| h.prods_of == r.prods_of) {
            Some(i) => by_config.push(i),
            None => {
                let t = lalr::build_as(&r, Some(if c.glr { ielr::Keep::Survivors } else { ielr::Keep::Action }));
                by_config.push(tables.len());
                tables.push((r, t));
            }
        }
    }
    let mut errs = Vec::new();
    for (i, member) in empty.iter().enumerate() {
        if member.iter().any(|&m| m) {
            let rule = &c.rules[g.starts[i].0];
            let mut d = crate::diag::Diagnostic::error(rule.span, format!("start rule `{}` matches nothing", rule.name));
            if let Some(when) = describe_set(&c.features, &configs, member) {
                d = d.note(when);
            }
            errs.push(d.note("its alternatives, or the rules they use, are all left out by `#[when]`"));
        }
    }
    if !errs.is_empty() {
        return Err(errs);
    }
    Ok(Variants { tables, by_config, configs })
}

pub fn build(c: &Checked) -> Grammar {
    let mut b = Builder {
        c,
        g: Grammar { terminals: vec![], nonterms: vec![], prods: vec![], starts: vec![], prods_of: vec![], missing: vec![], prec_levels: c.precs.iter().map(|l| (l.span, c.prec_groups[l.group].as_ref().map(|n| n.node.clone()))).collect() },
        rule_nt: HashMap::new(),
        macro_nt: HashMap::new(),
        builder_nt: HashMap::new(),
        queue: vec![],
    };
    b.terminals();
    for &s in &c.starts {
        let nt = b.rule_nonterm(s);
        let start = b.add_nonterm(format!("{}'", c.rules[s].name), c.rules[s].ty.clone(), NontermKind::Start(s));
        b.g.prods.push(Production {
            lhs: start,
            rhs: vec![GSym::N(nt), GSym::T(T_EOF)],
            action: ProdAction::Accept,
            prec: None,
            when: None,
            construct: None,
            prefer: false,
            idle: false,
            span: c.rules[s].span,
        });
        b.g.starts.push((s, start));
    }
    // Collect all reachable rules first, then expand them in declaration order.
    // Productions are then numbered in declaration order, so the earlier alternative wins reduce/reduce conflicts (as in yacc).
    let mut i = 0;
    while i < b.queue.len() {
        let r = b.queue[i];
        i += 1;
        for alt in &c.rules[r].alts {
            for it in &alt.items {
                b.discover(&it.sym);
            }
        }
    }
    let mut order = b.queue.clone();
    order.sort();
    for r in order {
        // An `#[inline]` rule is a nonterminal only as the argument of `list` and the like
        if b.rule_nt.contains_key(&r) {
            b.expand_rule(r);
        }
    }
    // `#[missing]` values: the hidden rules' empty productions, after all the others
    if c.repair {
        for m in &c.missing {
            let target = match m.target {
                Sym::Token(k) => GSym::T(k + 2),
                Sym::Rule(r) => match b.rule_nt.get(&r) {
                    Some(&n) => GSym::N(n),
                    // Not in the grammar, so never inserted
                    None => continue,
                },
                _ => continue,
            };
            b.rule_nonterm(m.rule);
            let p = b.g.prods.len();
            b.expand_rule(m.rule);
            b.g.missing.push((target, p));
        }
    }
    for p in b.g.prods.iter_mut().filter(|p| p.rhs.is_empty()) {
        p.idle = match &p.action {
            ProdAction::User(a) => !acts(c, a),
            _ => true,
        };
    }
    // Keep production numbering stable: augmented rules first, then creation order
    let mut prods_of = vec![vec![]; b.g.nonterms.len()];
    for (i, p) in b.g.prods.iter().enumerate() {
        prods_of[p.lhs].push(i);
    }
    b.g.prods_of = prods_of;
    b.g
}

/// Whether an action may do more than make a value: fail, report, perform an operation, call an extern
fn acts(c: &Checked, a: &UserAction) -> bool {
    fn expr(c: &Checked, e: &TExpr, seen: &mut Vec<usize>) -> bool {
        let here = match &e.kind {
            TExprKind::Fail(..) => true,
            TExprKind::Binary(BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr, _, _) => true,
            TExprKind::Call(Callee::Builtin(b), _) => matches!(b, Builtin::IntOfString | Builtin::FloatOfString | Builtin::IntOfBase | Builtin::FloatOfHex | Builtin::Unescape | Builtin::Trace),
            TExprKind::Call(Callee::Fun(f), _) => {
                !seen.contains(f) && {
                    seen.push(*f);
                    expr(c, &c.funs[*f].body, seen)
                }
            }
            TExprKind::Call(..) => true,
            _ => false,
        };
        here || e.children().into_iter().any(|x| expr(c, x, seen))
    }
    let inline = |s: &SlotSrc| matches!(s, SlotSrc::Inline(a) if acts(c, a));
    expr(c, &c.rules[a.rule].alts[a.alt].action, &mut vec![]) || a.slots.iter().any(inline)
}

/// An expanded right-hand side: (symbols, slots, `#[prec]`, `#[when]` and `#[prefer]` from the `#[inline]` side)
type Expanded = (Vec<GSym>, Vec<SlotSrc>, Option<PrecSym>, Option<When>, bool);

struct Builder<'a> {
    c: &'a Checked,
    g: Grammar,
    rule_nt: HashMap<usize, usize>,
    macro_nt: HashMap<(Macro, Vec<GSym>), usize>,
    builder_nt: HashMap<(Macro, Vec<GSym>), usize>,
    /// Rules whose productions have not been created yet
    queue: Vec<usize>,
}

impl<'a> Builder<'a> {
    fn terminals(&mut self) {
        let c = self.c;
        let mut tprec: HashMap<usize, Prec> = HashMap::new();
        for (lv, p) in c.precs.iter().enumerate() {
            for s in &p.syms {
                if let PrecSym::Token(t) = s {
                    tprec.insert(*t, Prec::of(p, lv));
                }
            }
        }
        self.g.terminals.push(Terminal { name: "EOF".into(), ty: Ty::Unit, has_value: false, prec: None, when: None, display: None, guarded: None });
        self.g.terminals.push(Terminal { name: "error".into(), ty: Ty::Named(c.syntax_error_type), has_value: true, prec: None, when: None, display: None, guarded: None });
        for (i, t) in c.tokens.iter().enumerate() {
            // A hidden terminal has the precedence of its token
            let guard = t.guarded.as_ref().map(|&(k, _)| (&c.guards[k], k));
            self.g.terminals.push(Terminal {
                name: t.display(),
                ty: t.ty.clone(),
                has_value: t.has_value,
                prec: tprec.get(&guard.map_or(i, |(g, _)| g.token)).copied(),
                when: t.when.clone(),
                display: guard.map(|(g, _)| g.display.clone()),
                guarded: guard.map(|(g, k)| (g.token + FIRST_TOKEN, k)),
            });
        }
    }

    fn add_nonterm(&mut self, name: String, ty: Ty, kind: NontermKind) -> usize {
        self.g.nonterms.push(Nonterm { name, ty, kind });
        self.g.nonterms.len() - 1
    }

    /// Push rules reachable from a symbol onto `queue` (without creating productions yet).
    fn discover(&mut self, s: &Sym) {
        match s {
            Sym::Rule(r) => {
                if self.c.rules[*r].inline {
                    if !self.queue.contains(r) {
                        self.queue.push(*r);
                    }
                } else {
                    self.rule_nonterm(*r);
                }
            }
            Sym::Apply(_, args) => {
                for a in args {
                    match a {
                        // Not expanded there: a rule like the others
                        Sym::Rule(r) => {
                            self.rule_nonterm(*r);
                        }
                        a => self.discover(a),
                    }
                }
            }
            _ => {}
        }
    }

    fn rule_nonterm(&mut self, r: usize) -> usize {
        if let Some(&n) = self.rule_nt.get(&r) {
            return n;
        }
        let rule = &self.c.rules[r];
        let n = self.add_nonterm(rule.name.clone(), rule.ty.clone(), NontermKind::Rule(r));
        self.rule_nt.insert(r, n);
        if !self.queue.contains(&r) {
            self.queue.push(r);
        }
        n
    }

    fn sym_ty(&self, s: GSym) -> Ty {
        match s {
            GSym::T(t) => self.g.terminals[t].ty.clone(),
            GSym::N(n) => self.g.nonterms[n].ty.clone(),
        }
    }

    /// Convert a symbol to an expanded grammar symbol (`#[inline]` is handled by the caller).
    fn gsym(&mut self, s: &Sym) -> GSym {
        match s {
            Sym::Token(t) => GSym::T(t + FIRST_TOKEN),
            Sym::Error => GSym::T(T_ERROR),
            Sym::Rule(r) => GSym::N(self.rule_nonterm(*r)),
            Sym::Apply(m, args) => {
                let args: Vec<GSym> = args.iter().map(|a| self.gsym(a)).collect();
                GSym::N(self.macro_nonterm(*m, args))
            }
        }
    }

    fn macro_nonterm(&mut self, m: Macro, args: Vec<GSym>) -> usize {
        let key = (m, args.clone());
        if let Some(&n) = self.macro_nt.get(&key) {
            return n;
        }
        let names: Vec<&str> = args.iter().map(|a| self.g.sym_name(*a)).collect();
        let name = format!("{}({})", m.name(), names.join(", "));
        let x = *args.last().unwrap();
        let elem = self.sym_ty(x);
        let ty = if m == Macro::Option { Ty::option(elem.clone()) } else { Ty::list(elem.clone()) };
        let n = self.add_nonterm(name, ty, NontermKind::Macro(m, args.clone()));
        self.macro_nt.insert(key, n);
        let span = Span::default();
        let prod = |g: &mut Grammar, rhs: Vec<GSym>, action| g.prods.push(Production { lhs: n, rhs, action, prec: None, when: None, construct: None, prefer: false, idle: false, span });
        match m {
            Macro::Option => {
                prod(&mut self.g, vec![], ProdAction::OptNone);
                prod(&mut self.g, vec![x], ProdAction::OptSome);
            }
            Macro::List | Macro::NonemptyList | Macro::SeparatedNonemptyList => {
                let b = self.builder(m, &args, elem);
                prod(&mut self.g, vec![GSym::N(b)], ProdAction::ListFreeze);
            }
            Macro::SeparatedList => {
                let ne = self.macro_nonterm(Macro::SeparatedNonemptyList, args);
                let prod = |g: &mut Grammar, rhs: Vec<GSym>, action| g.prods.push(Production { lhs: n, rhs, action, prec: None, when: None, construct: None, prefer: false, idle: false, span });
                prod(&mut self.g, vec![], ProdAction::ListEmpty);
                prod(&mut self.g, vec![GSym::N(ne)], ProdAction::Identity);
            }
        }
        n
    }

    /// Helper symbol that builds a list by left recursion.
    fn builder(&mut self, m: Macro, args: &[GSym], elem: Ty) -> usize {
        let key = (m, args.to_vec());
        if let Some(&n) = self.builder_nt.get(&key) {
            return n;
        }
        let names: Vec<&str> = args.iter().map(|a| self.g.sym_name(*a)).collect();
        let name = format!("{}_rev({})", m.name(), names.join(", "));
        let n = self.add_nonterm(name, Ty::list(elem.clone()), NontermKind::Builder { elem });
        self.builder_nt.insert(key, n);
        let x = *args.last().unwrap();
        let span = Span::default();
        let prod = |g: &mut Grammar, rhs: Vec<GSym>, action| g.prods.push(Production { lhs: n, rhs, action, prec: None, when: None, construct: None, prefer: false, idle: false, span });
        match m {
            Macro::List => {
                prod(&mut self.g, vec![], ProdAction::BuilderNil);
                prod(&mut self.g, vec![GSym::N(n), x], ProdAction::BuilderCons { list: 0, elem: 1 });
            }
            Macro::NonemptyList => {
                prod(&mut self.g, vec![x], ProdAction::BuilderSingle);
                prod(&mut self.g, vec![GSym::N(n), x], ProdAction::BuilderCons { list: 0, elem: 1 });
            }
            Macro::SeparatedNonemptyList => {
                prod(&mut self.g, vec![x], ProdAction::BuilderSingle);
                prod(&mut self.g, vec![GSym::N(n), args[0], x], ProdAction::BuilderCons { list: 0, elem: 2 });
            }
            _ => unreachable!(),
        }
        n
    }

    /// Expand an alternative's right-hand side. `#[inline]` is expanded into all combinations.
    /// Returns: (right-hand side, slots, `#[prec]` from the `#[inline]` side)
    fn expand_items(&mut self, rule: usize, alt: usize) -> Vec<Expanded> {
        let items = self.c.rules[rule].alts[alt].items.clone();
        let mut acc: Vec<Expanded> = vec![(vec![], vec![], None, None, false)];
        for it in &items {
            match &it.sym {
                Sym::Rule(r) if self.c.rules[*r].inline => {
                    let mut next = Vec::new();
                    for (syms, slots, prec, when, pref) in &acc {
                        for a in 0..self.c.rules[*r].alts.len() {
                            for (isyms, islots, iprec, iwhen, ipref) in self.expand_items(*r, a) {
                                let off = syms.len();
                                let mut ua = UserAction { rule: *r, alt: a, slots: islots, range: (0, isyms.len()) };
                                ua.shift(off);
                                let inner_prec = self.c.rules[*r].alts[a].prec.clone().or(iprec);
                                let mut s2 = syms.clone();
                                s2.extend(isyms);
                                let mut sl2 = slots.clone();
                                sl2.push(SlotSrc::Inline(Box::new(ua)));
                                let iwhen = When::and(iwhen.as_ref(), When::and(self.c.rules[*r].when.as_ref(), self.c.rules[*r].alts[a].when.as_ref()).as_ref());
                                let ipref = ipref || self.c.rules[*r].alts[a].prefer;
                                next.push((s2, sl2, prec.clone().or(inner_prec), When::and(when.as_ref(), iwhen.as_ref()), *pref || ipref));
                            }
                        }
                    }
                    acc = next;
                }
                s => {
                    let g = self.gsym(s);
                    for (syms, slots, _, _, _) in &mut acc {
                        slots.push(SlotSrc::Rhs(syms.len()));
                        syms.push(g);
                    }
                }
            }
        }
        acc
    }

    fn prec_of(&self, p: &PrecSym) -> Option<Prec> {
        for (lv, l) in self.c.precs.iter().enumerate() {
            if l.syms.contains(p) {
                return Some(Prec::of(l, lv));
            }
        }
        None
    }

    fn expand_rule(&mut self, r: usize) {
        let lhs = self.rule_nt[&r];
        for a in 0..self.c.rules[r].alts.len() {
            let alt_prec = self.c.rules[r].alts[a].prec.clone();
            let span = self.c.rules[r].alts[a].span;
            let own_when = When::and(self.c.rules[r].when.as_ref(), self.c.rules[r].alts[a].when.as_ref());
            let rule = &self.c.rules[r];
            let construct = rule.alts[a].name.clone().or_else(|| rule.when.as_ref().and(rule.display.clone()));
            for (rhs, slots, inner_prec, inner_when, inner_prefer) in self.expand_items(r, a) {
                // Precedence: the alternative's #[prec] > the #[inline] side's #[prec] > rightmost terminal with a precedence
                let prec = match alt_prec.clone().or(inner_prec) {
                    Some(p) => self.prec_of(&p),
                    None => rhs.iter().rev().find_map(|s| match s {
                        GSym::T(t) => self.g.terminals[*t].prec,
                        _ => None,
                    }),
                };
                let n = rhs.len();
                self.g.prods.push(Production {
                    lhs,
                    rhs,
                    action: ProdAction::User(UserAction { rule: r, alt: a, slots, range: (0, n) }),
                    prec,
                    when: When::and(own_when.as_ref(), inner_when.as_ref()),
                    construct: construct.clone(),
                    prefer: self.c.rules[r].alts[a].prefer || inner_prefer,
                    idle: false,
                    span,
                });
            }
        }
    }
}
