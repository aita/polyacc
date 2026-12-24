//! What a function needs and does (`Fun::flags`), computed from the bodies: the least solution
//! over the calls.

use crate::ir::code::*;

/// Set the flags of all functions, and what their parameters and `loops` say about `Again`
pub fn set(code: &mut Code) {
    let all = flags(code);
    for (f, flags) in code.funs.iter_mut().zip(all) {
        let mut agains = Agains(vec![]);
        f.body.visit(&mut agains);
        f.loops = !agains.0.is_empty();
        for i in 0..f.params.len() {
            f.params[i].assigned = agains.0.iter().any(|a| a.iter().any(|(j, _)| *j == i));
            f.params[i].walked = walked(&code.types, f, i);
        }
        f.flags = flags;
    }
}

struct Agains(Vec<Vec<(usize, Atom)>>);

impl Visit for Agains {
    fn end(&mut self, e: &End) {
        if let End::Again(xs) = e {
            self.0.push(xs.clone());
        }
    }
}

/// The flags of each function
pub fn flags(code: &Code) -> Vec<Flags> {
    let owns: Vec<Own> = code.funs.iter().map(Own::of).collect();
    let mut out: Vec<Flags> = owns.iter().map(|o| o.flags.clone()).collect();
    loop {
        let mut changed = false;
        for (f, own) in owns.iter().enumerate() {
            for &(g, here) in &own.calls {
                let callee = out[g.index()].clone();
                let me = &mut out[f];
                let before = me.clone();
                me.fails = me.fails.max(callee.fails);
                me.reports |= callee.reports;
                me.traces |= callee.traces;
                merge(&mut me.reads, &callee.reads);
                merge(&mut me.writes, &callee.writes);
                merge(&mut me.allocates, &callee.allocates);
                merge(&mut me.externs, &callee.externs);
                if here {
                    me.uses_loc = me.uses_loc.max(callee.uses_loc);
                }
                changed |= *me != before;
            }
        }
        if !changed {
            break;
        }
    }
    // The functions that each one reaches through calls
    let mut stack = vec![false; owns.len()];
    for (f, s) in stack.iter_mut().enumerate() {
        let (mut seen, mut todo) = (vec![false; owns.len()], vec![f]);
        while let (Some(g), false) = (todo.pop(), *s) {
            for (h, _) in &owns[g].calls {
                *s |= h.index() == f;
                if !std::mem::replace(&mut seen[h.index()], true) {
                    todo.push(h.index());
                }
            }
        }
    }
    for ((f, own), s) in out.iter_mut().zip(&owns).zip(stack) {
        f.recursion = match (s, own.loops) {
            (true, _) => Recursion::Stack,
            (false, true) => Recursion::Loop,
            (false, false) => Recursion::None,
        };
    }
    out
}

fn merge<T: Ord + Copy>(a: &mut Vec<T>, b: &[T]) {
    for x in b {
        if let Err(k) = a.binary_search(x) {
            a.insert(k, *x);
        }
    }
}

/// What a function does itself
struct Own<'a> {
    fun: &'a Fun,
    flags: Flags,
    /// The functions it calls, and whether with its own location
    calls: Vec<(FunId, bool)>,
    loops: bool,
}

impl<'a> Own<'a> {
    fn of(fun: &'a Fun) -> Own<'a> {
        let mut o = Own { fun, flags: Flags::default(), calls: vec![], loops: false };
        fun.body.visit(&mut o);
        o
    }

    fn here(&mut self, a: &Atom, when: When) {
        if *a == Atom::Here {
            self.flags.uses_loc = self.flags.uses_loc.max(when);
        }
    }

    fn op(&mut self, op: &Op, ty: Option<TyId>) {
        let at = match op {
            Op::Arith(_, _, at) | Op::Wide(_, at) => {
                self.flags.fails = self.flags.fails.max(When::Checked63);
                self.here(at, When::Checked63);
                Some(at)
            }
            Op::Checked(_, _, at) => {
                self.flags.fails = When::Always;
                self.here(at, When::Always);
                Some(at)
            }
            Op::Extern { ext, at, .. } => {
                self.flags.fails = When::Always;
                merge(&mut self.flags.externs, &[*ext]);
                self.here(at, When::Always);
                Some(at)
            }
            Op::Call { fun, at, .. } => {
                self.calls.push((*fun, *at == Atom::Here));
                Some(at)
            }
            Op::Trace(..) => {
                self.flags.traces = true;
                None
            }
            Op::State(h) => {
                merge(&mut self.flags.reads, &[*h]);
                None
            }
            Op::RangeLoc { lo, hi } => {
                self.flags.uses_rhs_locs |= *lo > 0 || lo < hi;
                if *lo == 0 && *hi == 0 {
                    self.here(&Atom::Here, When::Always);
                }
                None
            }
            _ => None,
        };
        // `Here` as an operand like others
        for a in op.atoms() {
            if !at.is_some_and(|at| std::ptr::eq(at, a)) {
                self.here(a, When::Always);
            }
        }
        if let (true, Some(t)) = (allocates(op), ty) {
            merge(&mut self.flags.allocates, &[t]);
        }
    }
}

/// Whether the operation makes a value that is more than a scalar or a part of an operand
fn allocates(op: &Op) -> bool {
    match op {
        Op::Prim(p, _) => {
            use Prim::*;
            matches!(p, IntToStr | Join | Append | Reverse | Chars | CharOf | Quote | WithLoc | MapGet | MapSet | MapRemove | FloatToStr | Slice | Replace | Trim | TrimStart | TrimEnd | ToLower | ToUpper | Split | JoinWith)
        }
        Op::Checked(Checked::Unescape, ..) => true,
        Op::Ctor { .. } | Op::Record { .. } | Op::Tuple(_) | Op::List(_) | Op::Prepend(..) | Op::Some(_) | Op::Concat(_) => true,
        _ => false,
    }
}

impl Visit for Own<'_> {
    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { var, op } => self.op(op, Some(self.fun.vars[var.index()].ty)),
            Stmt::Do(op) => self.op(op, None),
            Stmt::Report { diagnostic, .. } => {
                self.flags.reports = true;
                diagnostic.iter().for_each(|a| self.here(a, When::Always));
            }
            Stmt::SetState { handler, value } => {
                merge(&mut self.flags.writes, &[*handler]);
                self.here(value, When::Always);
            }
            Stmt::Unpack { .. } | Stmt::Join { .. } => {}
        }
    }

    fn end(&mut self, e: &End) {
        match e {
            End::Yield(xs) => xs.iter().for_each(|a| self.here(a, When::Always)),
            End::Again(xs) => {
                self.loops = true;
                xs.iter().for_each(|(_, a)| self.here(a, When::Always));
            }
            End::Fail { at, .. } => {
                self.flags.fails = When::Always;
                self.here(at, When::Always);
            }
            End::If { .. } | End::Match(_) => {}
        }
    }

    fn atom(&mut self, a: &Atom) {
        self.flags.uses_rhs_locs |= matches!(a, Atom::RhsLoc(_));
    }
}

/// Whether nobody can observe that the operation is done, other than by its value. (An overflow of
/// an `int` of 63 bits counts as its value: without a use, there is no error.)
pub fn pure(op: &Op, flags: &[Flags]) -> bool {
    match op {
        Op::Checked(..) | Op::Extern { .. } | Op::Trace(..) => false,
        Op::Call { fun, .. } => {
            let f = &flags[fun.index()];
            f.fails != When::Always && !f.reports && f.writes.is_empty() && !f.traces
        }
        _ => true,
    }
}

/// The same for what a `Join` runs
pub fn pure_end(e: &End, flags: &[Flags]) -> bool {
    fn block(b: &Block, flags: &[Flags]) -> bool {
        b.stmts.iter().all(|s| match s {
            Stmt::Let { op, .. } | Stmt::Do(op) => pure(op, flags),
            Stmt::Unpack { .. } => true,
            Stmt::Join { end, .. } => pure_end(end, flags),
            Stmt::Report { .. } | Stmt::SetState { .. } => false,
        }) && pure_end(&b.end, flags)
    }
    let guards = match e {
        End::Match(m) => m.arms.iter().all(|a| a.guard.as_ref().is_none_or(|g| block(g, flags))),
        End::Fail { .. } | End::Again(_) => false,
        _ => true,
    };
    guards && e.branches().into_iter().all(|b| block(b, flags))
}

/// Whether the function only walks the list that is its parameter `i`: every `match` on it takes at
/// most its rest, which is what every `Again` gives it, and nothing else uses it
pub fn walked(types: &Types, f: &Fun, i: usize) -> bool {
    struct Walk {
        list: VarId,
        /// Uses of it, and those that are matches
        uses: usize,
        matched: usize,
        rests: Vec<VarId>,
        whole: bool,
    }
    impl Visit for Walk {
        fn atom(&mut self, a: &Atom) {
            self.uses += (a.var() == Some(self.list)) as usize;
        }
        fn end(&mut self, e: &End) {
            let End::Match(m) = e else { return };
            for k in (0..m.on.len()).filter(|&k| m.on[k].var() == Some(self.list)) {
                self.matched += 1;
                for (a, p) in m.arms.iter().flat_map(|a| a.alts.iter().map(move |ps| (a, &ps[k]))) {
                    // Another alternative may bind the same variable to a part of another value
                    let rest = |ps: &Vec<Pat>, y: &VarId| matches!(&ps[k], Pat::List { rest: Some(r), .. } if matches!(&**r, Pat::Bind(z, _) if z == y));
                    match p {
                        Pat::Any | Pat::List { rest: None, .. } => {}
                        Pat::List { rest: Some(r), .. } => match &**r {
                            Pat::Any => {}
                            Pat::Bind(y, r) if **r == Pat::Any && a.alts.iter().all(|ps| rest(ps, y)) => self.rests.push(*y),
                            _ => self.whole = true,
                        },
                        _ => self.whole = true,
                    }
                }
            }
        }
    }
    let list = f.params[i].var;
    if !matches!(types.get(f.vars[list.index()].ty), Type::List(_)) {
        return false;
    }
    let mut agains = Agains(vec![]);
    f.body.visit(&mut agains);
    let next: Vec<&Atom> = agains.0.iter().flatten().filter(|(j, _)| *j == i).map(|(_, a)| a).collect();
    if next.is_empty() {
        return false;
    }
    let mut w = Walk { list, uses: 0, matched: 0, rests: vec![], whole: false };
    f.body.visit(&mut w);
    !w.whole && w.uses == w.matched && next.iter().all(|a| a.var().is_some_and(|v| w.rests.contains(&v)))
}
