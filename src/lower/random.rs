//! Random specs whose actions use all of Pact, for the tests that compare two ways to run them:
//! functions (with structural recursion), patterns of all kinds, guards, strings, lists, maps,
//! errors, reports, effects and inlined rules. The externs `note_*` are there to make the order of
//! evaluation visible: the tests implement them to record their calls, and to fail at times.
//!
//! The names of variables are few, so that they shadow each other often.

use std::fmt;

pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }

    fn one_in(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// Every spec starts with this
const HEAD: &str = r##"grammar Random

type E = P | Q | S
type V = A(int) | B(string, V) | N { n: int, loc: loc } | M { xs: List<int>, e: E } | Z
type R = { a: int, s: string, v: V }
diagnostic(RN01) Coded(int)
diagnostic Plain

extern note_int(int) -> int
extern note_str(string) -> string
extern note_bool(bool) -> bool
extern note(int) -> ()

token NUM(int) = /[0-9]+/ -> parse_int($text)
token ID(string) = /[a-z]+/
token ";" "(" ")" "#" "%" "!" "?" "&" "="
skip /[ \n]+/
"##;

/// Inputs for the specs
pub const INPUTS: [&str; 14] = [
    "", "# 1 x;", "% 2 y;", "% (3);", "? z; ?;", "a b;", "! (5);", "& a; &b;", "! ; # 0 zz;", "= 4 5 6; = ; = 1;",
    "a; bb; x;", "a c; a; # 7 q; % 1 x; !;", "# ; a; a; a;", "= 2 2 2 2; ! (9); c d; ? (3); ! 1;",
];

#[derive(Clone, PartialEq, Debug)]
enum T {
    Int,
    Bool,
    Str,
    Unit,
    Loc,
    E,
    V,
    R,
    List(Box<T>),
    Opt(Box<T>),
    Tup(Vec<T>),
    Map(Box<T>, Box<T>),
}

impl fmt::Display for T {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            T::Int => write!(f, "int"),
            T::Bool => write!(f, "bool"),
            T::Str => write!(f, "string"),
            T::Unit => write!(f, "()"),
            T::Loc => write!(f, "loc"),
            T::E => write!(f, "E"),
            T::V => write!(f, "V"),
            T::R => write!(f, "R"),
            T::List(t) => write!(f, "List<{}>", t),
            T::Opt(t) => write!(f, "Option<{}>", t),
            T::Tup(ts) => write!(f, "({})", ts.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", ")),
            T::Map(k, v) => write!(f, "Map<{}, {}>", k, v),
        }
    }
}

struct Sig {
    name: String,
    params: Vec<T>,
    ret: T,
    /// It may only be called with a part of the parameter's value as its first argument
    rec: bool,
    /// It reports
    reports: bool,
}

/// What an expression may use, besides variables
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// A function or a clause of a handler
    Pure,
    /// An action or guard with this many slots: operations, `$loc`
    Action,
    /// The check function and what it calls
    Check,
}

struct Gen {
    r: Rng,
    funs: Vec<Sig>,
    env: Vec<(String, T)>,
    place: Place,
    /// Calls of functions that this body may still have, so that running it stays short
    calls: usize,
    /// The handlers' state, if operations are declared
    state: T,
    /// The names of the symbols of the alternative
    slots: Vec<&'static str>,
    /// The expression is matched on: an empty list, `None` or map in it needs its type
    infer: bool,
    /// The names before an `@` in the pattern made last
    wholes: Vec<(String, T)>,
    /// Whether there are operations with a handler, and a guarded terminal
    all: bool,
}

/// A piece of a pattern: text, or a place for a variable (`true`: `x @ `, before a pattern)
#[derive(Clone)]
enum Piece {
    Text(String),
    Hole(T, bool, Option<String>),
}

const NAMES: [&str; 6] = ["x", "y", "z", "t", "v", "w"];

/// The spec for a seed
#[allow(dead_code)]
pub fn spec(seed: u64) -> String {
    generate(seed, true)
}

/// One without effects and guarded terminals, for the targets that do not have them yet
#[allow(dead_code)]
pub fn plain_spec(seed: u64) -> String {
    generate(seed, false)
}

fn generate(seed: u64, all: bool) -> String {
    let mut g = Gen { r: Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15)), funs: vec![], env: vec![], place: Place::Pure, calls: 0, state: T::Int, slots: vec![], infer: false, wholes: vec![], all };
    for _ in 0..7 {
        g.r.below(2);
    }
    g.spec()
}

impl Gen {
    fn spec(&mut self) -> String {
        let mut out = HEAD.to_string() + &self.swap();
        for k in 0..2 + self.r.below(4) {
            out.push_str(&self.fun(k));
        }
        if self.all {
            out.push_str(&self.handler());
        }
        out.push_str("\nstart main\n");
        self.place = Place::Action;
        let item = self.ty(2);
        out.push_str("\n#[check(check)]\nrule main = | xs=list(item) -> xs\n\nrule item =\n");
        let alts: [(&str, &[(&str, T)]); 8] = [
            ("\"#\" x=NUM y=ID", &[("x", T::Int), ("y", T::Str)]),
            ("\"%\" x=inl", &[("x", T::V)]),
            ("\"!\" y=opt", &[("y", T::Int)]),
            ("\"?\" x=option(ID) y=opt", &[("x", T::Opt(Box::new(T::Str))), ("y", T::Int)]),
            ("\"&\" ID", &[]),
            ("\"=\" xs=list(NUM)", &[("xs", T::List(Box::new(T::Int)))]),
            ("ID z=ID", &[("z", T::Str)]),
            ("x=ID", &[("x", T::Str)]),
        ];
        for (rhs, slots) in &alts {
            let guard = if self.all && *rhs == "ID z=ID" { format!("ID if {} z=ID", { self.start(&[], 1); self.expr(&T::Bool, 2) }) } else { rhs.to_string() };
            self.start(slots, 2);
            out.push_str(&format!("  | {} \";\" -> {}\n", guard, self.expr(&item, 4)));
        }
        for (rule, ty) in [("inl", T::V), ("opt", T::Int)] {
            out.push_str(&format!("\n#[inline]\nrule {} =\n", rule));
            let alts: [(&str, &[(&str, T)]); 3] = [("x=NUM ID", &[("x", T::Int)]), ("\"(\" x=NUM \")\"", &[("x", T::Int)]), ("", &[])];
            for (rhs, slots) in &alts[if rule == "inl" { 0..2 } else { 1..3 }] {
                self.start(slots, 1);
                out.push_str(&format!("  | {} -> {}\n", rhs, self.expr(&ty, 3)));
            }
        }
        self.place = Place::Check;
        let main = T::List(Box::new(item.clone()));
        self.start(&[("xs", main.clone())], 2);
        self.slots.clear();
        let first = self.expr(&T::Unit, 4);
        self.env.push(("x".into(), item));
        out.push_str(&format!("\nfn check(xs: {}) -> () =\n  ({})\n  match xs with\n  | [] -> ()\n  | [x, ..rest] -> ({}); check(rest)\n", main, first, self.expr(&T::Unit, 3)));
        out
    }

    /// Begin an expression with these variables
    fn start(&mut self, vars: &[(&'static str, T)], calls: usize) {
        self.env = vars.iter().map(|(x, t)| (x.to_string(), t.clone())).collect();
        self.slots = vars.iter().map(|(x, _)| *x).collect();
        self.calls = calls;
    }

    fn ty(&mut self, depth: usize) -> T {
        match self.r.below(if depth == 0 { 8 } else { 14 }) {
            0 | 1 => T::Int,
            2 => T::Bool,
            3 => T::Str,
            4 => T::E,
            5 | 6 => T::V,
            7 => if self.r.one_in(3) { T::Unit } else { T::R },
            8 | 9 => T::List(Box::new(self.ty(depth - 1))),
            10 => T::Opt(Box::new(self.ty(depth - 1))),
            11 | 12 => T::Tup((0..2 + self.r.below(2)).map(|_| self.ty(depth - 1)).collect()),
            _ => {
                let k = [T::Int, T::Str, T::E][self.r.below(3)].clone();
                T::Map(Box::new(k), Box::new(self.ty(0)))
            }
        }
    }

    /// `fn f<k>`: half of them recursive, on a list or a `V`
    fn fun(&mut self, k: usize) -> String {
        let name = format!("f{}", k);
        let rec = self.r.one_in(2);
        let elem = self.ty(1);
        let walked = if self.r.one_in(3) { T::V } else { T::List(Box::new(elem.clone())) };
        let mut params: Vec<T> = (0..1 + self.r.below(3)).map(|_| self.ty(1)).collect();
        if rec {
            params[0] = walked.clone();
        }
        let ret = self.ty(1);
        let names = ["p", "x", "y"];
        self.env = names.iter().zip(&params).map(|(x, t)| (x.to_string(), t.clone())).collect();
        self.calls = 2;
        self.place = Place::Pure;
        let head: Vec<String> = names.iter().zip(&params).map(|(x, t)| format!("{}: {}", x, t)).collect();
        let head = format!("\nfn {}({}) -> {} =\n  ", name, head.join(", "), ret);
        let sig = Sig { name, params, ret: ret.clone(), rec, reports: false };
        let body = if rec {
            let base = self.env.len();
            let first = self.expr(&ret, 2);
            self.funs.push(sig);
            type Arm = (&'static str, Vec<(&'static str, T)>);
            let (first_pat, arms): (&str, Vec<Arm>) = if walked == T::V {
                ("Z", vec![("B(z, part)", vec![("z", T::Str)]), ("B(_, part)", vec![])])
            } else {
                ("[]", vec![("[z, ..part]", vec![("z", elem.clone())]), ("[z, w, ..part]", vec![("z", elem.clone()), ("w", elem.clone())]), ("[_, ..part]", vec![])])
            };
            let mut body = format!("match p with\n  | {} -> {}", first_pat, first);
            for _ in 0..1 + self.r.below(3) {
                let (p, vars) = self.r.pick(&arms).clone();
                self.env.extend(vars.into_iter().map(|(x, t)| (x.to_string(), t)));
                self.env.push(("part".into(), walked.clone()));
                let guard = if self.r.one_in(2) { format!(" if {}", self.expr(&T::Bool, 1)) } else { String::new() };
                body.push_str(&format!("\n  | {}{} -> {}", p, guard, self.expr(&ret, 3)));
                self.env.truncate(base);
            }
            self.calls = 0;
            body.push_str(&format!("\n  | _ -> {}", self.expr(&ret, 2)));
            self.funs.last_mut().unwrap().rec = false;
            body
        } else {
            let body = self.expr(&ret, 4);
            self.funs.push(sig);
            body
        };
        head + &body + "\n"
    }

    fn handler(&mut self) -> String {
        self.state = if self.r.one_in(2) { T::Int } else { self.ty(1) };
        let st = self.state.clone();
        self.env.clear();
        self.calls = 1;
        let init = self.expr(&st, 1);
        let mut out = format!("\neffect Eff = | ask(int) -> int | tell(string) -> () | look({}) -> bool\n\nhandler H(st: {} = {}) : Eff =\n", T::V, st, init);
        for (op, param, ret) in [("ask", T::Int, T::Int), ("tell", T::Str, T::Unit), ("look", T::V, T::Bool)] {
            self.env = vec![("st".into(), st.clone()), ("x".into(), param)];
            self.calls = 2;
            // Also clauses that only read the state, or change it in one branch, or twice
            let result = self.expr(&ret, 2);
            let body = match self.r.below(5) {
                4 if ret == st => format!("let old = st in st := ({}); old", self.expr(&st, 2)),
                0 => result,
                1 => format!("(if {} then st := ({}) else ()); ({})", self.expr(&T::Bool, 1), self.expr(&st, 2), result),
                2 => format!("st := ({}); st := ({}); ({})", self.expr(&st, 1), self.expr(&st, 1), result),
                _ => format!("st := ({}); ({})", self.expr(&st, 2), result),
            };
            out.push_str(&format!("  | {}(x) -> {}\n", op, body));
        }
        out
    }

    // ---------------- Expressions ----------------

    /// An expression in parentheses, or one that needs none
    fn expr(&mut self, t: &T, depth: usize) -> String {
        if depth == 0 || self.r.one_in(6) {
            return self.leaf(t);
        }
        let d = depth - 1;
        match self.r.below(21) {
            20 => self.shuffle(t, d),
            0..=2 => self.let_(t, d),
            3 | 4 => format!("(if {} then {} else {})", self.expr(&T::Bool, d), self.expr(t, d), self.expr(t, d)),
            5..=8 => self.match_(t, d),
            9 => format!("(note({}); {})", self.expr(&T::Int, d), self.expr(t, d)),
            10 | 11 => self.call(t, d).unwrap_or_else(|| self.special(t, d)),
            12 => self.part(t, d).unwrap_or_else(|| self.special(t, d)),
            13 if self.r.one_in(4) => {
                let message = self.expr(&T::Str, d);
                if self.r.one_in(2) { format!("fail({}, loc: {})", message, self.expr(&T::Loc, d)) } else { format!("fail({})", message) }
            }
            13 => format!("trace({})", self.expr(t, d)),
            _ => self.special(t, d),
        }
    }

    fn leaf(&mut self, t: &T) -> String {
        if self.infer && matches!(t, T::List(_) | T::Opt(_) | T::Map(..)) {
            return self.typed(t, 0);
        }
        let vars: Vec<String> = self.visible().into_iter().filter(|(_, u)| u == t).map(|(x, _)| x).collect();
        if !vars.is_empty() && !self.r.one_in(4) {
            return self.r.pick(&vars).clone();
        }
        match t {
            T::Int => ["0", "1", "2", "3", "7", "9223372036854775807", "4611686018427387904"][[0, 1, 2, 3, 4, 0, 1, 2, 5, 6][self.r.below(10)]].into(),
            T::Bool => ["true", "false"][self.r.below(2)].into(),
            T::Str => ["\"a\"", "\"b\"", "\"\"", "\"é\""][self.r.below(4)].into(),
            T::Unit => "()".into(),
            T::Loc if self.place == Place::Action => {
                let slot = self.r.below(self.slots.len() + 1);
                self.slots.get(slot).map_or("$loc".into(), |x| format!("$loc({})", x))
            }
            // A location out of nothing
            T::Loc => "loc_of(Z)".into(),
            T::E => ["P", "Q", "S"][self.r.below(3)].into(),
            T::V => ["Z", "A(1)", "B(\"a\", Z)"][self.r.below(3)].into(),
            T::R => format!("R {{ a: {}, s: \"r\", v: Z }}", self.leaf(&T::Int)),
            T::List(_) => "[]".into(),
            T::Opt(_) => "None".into(),
            T::Tup(ts) => format!("({})", ts.iter().map(|t| self.leaf(t)).collect::<Vec<_>>().join(", ")),
            T::Map(..) => "map_empty()".into(),
        }
    }

    /// Values that take effects to compute, in variables that are used in another order than they are
    /// computed in, or in one branch only, or after more effects
    fn shuffle(&mut self, t: &T, d: usize) -> String {
        let operations = self.place == Place::Action && self.all;
        let mut out = String::from("(");
        let mut vars = vec![];
        for k in 0..2 + self.r.below(2) {
            let arg = if k > 0 && self.r.one_in(4) { format!("u{}", k - 1) } else { self.expr(&T::Int, 0) };
            let value = match self.r.below(if operations { 7 } else { 5 }) {
                0..=2 => format!("note_int({})", arg),
                3 => format!("{} * 3", arg),
                4 => format!("swap([1, 2], {}, {})", arg, k),
                5 => format!("ask({})", arg),
                _ => "(if look(Z) then 5 else 6)".into(),
            };
            out.push_str(&format!("let u{}: int = {} in ", k, value));
            vars.push(format!("u{}", k));
        }
        for k in (1..vars.len()).rev() {
            vars.swap(k, self.r.below(k + 1));
        }
        match self.r.below(5) {
            0 => out.push_str("note(8); "),
            1 if operations => out.push_str("tell(\"s\"); "),
            _ => {}
        }
        let (a, b, last) = (&vars[0], &vars[1], vars.last().unwrap());
        let n = match self.r.below(10) {
            8 => format!("(let w: int = note_int(3) * 2 in {} + w * w)", a),
            9 => format!("(match (note_int(5), {}) with (x, y) -> {} + x * y + x)", b, a),
            0 => format!("{} - {}", a, b),
            1 => format!("(if note_bool({} > 1) then {} else 4)", a, b),
            2 => format!("(if {} > 1 then {} else note_int(4))", a, b),
            3 => format!("(match ({}, {}) with | (1, x) -> x | (x, 2) -> x | (x, _) if x > 3 -> {} | _ -> 9)", a, b, last),
            4 => format!("(match note_int({}) with | 1 -> {} | _ -> 9)", a, b),
            5 => format!("swap([{}], {}, 1)", a, b),
            6 => format!("(if {} > 1 && note_bool({} > 2) then 1 else 2)", a, b),
            _ => format!("note_int({}) + {}", a, b),
        };
        if *t == T::Int {
            return out + &n + ")";
        }
        self.env.push(("v".into(), T::Int));
        let body = self.expr(t, d);
        self.env.pop();
        format!("{}let v: int = {} in {})", out, n, body)
    }

    /// A function whose parameters change their places in each round
    fn swap(&mut self) -> String {
        let args = ["x", "y", "z", "note_int(x)", "note_int(y + z)", "note_int(z)", "note_int(x * 2)", "x + y", "z - x"];
        let mut arg = || *self.r.pick(&args);
        let (a, b, c, d) = (arg(), arg(), arg(), arg());
        format!("\nfn swap(p: List<int>, x: int, y: int) -> int =\n  match p with\n  | [] -> x * 3 + y\n  | [z, ..part] if z > 1 -> swap(part, {}, {})\n  | [z, ..part] -> swap(part, {}, {})\n", a, b, c, d)
    }

    /// The variables that are not shadowed
    fn visible(&self) -> Vec<(String, T)> {
        let mut out: Vec<(String, T)> = vec![];
        for (x, t) in self.env.iter().rev() {
            if !out.iter().any(|(y, _)| x == y) {
                out.push((x.clone(), t.clone()));
            }
        }
        out
    }

    fn let_(&mut self, t: &T, d: usize) -> String {
        if self.r.one_in(8) {
            let u = self.ty(1);
            return format!("(let _ = {} in {})", self.typed(&u, d), self.expr(t, d));
        }
        let u = self.ty(2);
        let infer = std::mem::replace(&mut self.infer, false);
        let e = self.expr(&u, d);
        self.infer = infer;
        let depth = self.env.len();
        let p = if self.r.one_in(2) { self.irrefutable(&u, 2) } else { vec![Piece::Hole(u.clone(), false, None)] };
        let p = self.name_holes(p, 2);
        let body = self.expr(t, d);
        self.env.truncate(depth);
        format!("(let {}: {} = {} in {})", p, u, e, body)
    }

    fn match_(&mut self, t: &T, d: usize) -> String {
        let u = if self.r.one_in(3) { T::Tup((0..2 + self.r.below(2)).map(|_| self.ty(1)).collect()) } else { self.ty(2) };
        // Often a tuple that is taken apart at once
        let infer = std::mem::replace(&mut self.infer, true);
        let on = match &u {
            T::Tup(ts) if self.r.below(4) > 0 => format!("({})", ts.clone().iter().map(|t| self.expr(t, d)).collect::<Vec<_>>().join(", ")),
            _ => self.expr(&u, d),
        };
        self.infer = infer;
        let mut out = format!("(match {} with", on);
        let n = 1 + self.r.below(4);
        for k in 0..n {
            let depth = self.env.len();
            let p = if k + 1 == n { vec![Piece::Hole(u.clone(), false, None)] } else { self.pat(&u, 3) };
            let p = if k + 1 < n && self.r.one_in(3) { self.alternatives(p, &u) } else { self.name_holes(p, 3) };
            let guard = if k + 1 < n && self.r.one_in(3) { format!(" if {}", self.guard(d)) } else { String::new() };
            let wholes = std::mem::take(&mut self.wholes);
            // The code of an arm seldom has a use for the whole of what it takes apart: make one, of one name
            let body = match wholes.is_empty() || self.r.one_in(2) {
                true => self.expr(t, d),
                false => {
                    let (x, u) = self.r.pick(&wholes).clone();
                    self.use_whole(&x, &u, t, d)
                }
            };
            out.push_str(&format!(" | {}{} -> {}", p, guard, body));
            self.env.truncate(depth);
        }
        out + ")"
    }

    /// A `t` that needs the variable `x`: a part of it if it is a tuple with one, else what it is bound to is not looked at
    fn use_whole(&mut self, x: &str, u: &T, t: &T, d: usize) -> String {
        let part = if let T::Tup(ts) = u { ts.iter().position(|p| p == t).map(|k| (k, ts.len())) } else { None };
        match part {
            Some((k, n)) => {
                let ps: Vec<&str> = (0..n).map(|i| if i == k { "used" } else { "_" }).collect();
                format!("(let ({}) = {} in used)", ps.join(", "), x)
            }
            None => format!("(let used: {} = {} in {})", u, x, self.expr(t, d)),
        }
    }

    /// The guard of an arm: no operations
    fn guard(&mut self, d: usize) -> String {
        let place = self.place;
        if place == Place::Action {
            self.place = Place::Pure;
        }
        let g = self.expr(&T::Bool, d.min(2));
        self.place = place;
        g
    }

    /// A call of a function or an operation that gives a `t`
    fn call(&mut self, t: &T, d: usize) -> Option<String> {
        if self.calls == 0 {
            return None;
        }
        if self.place == Place::Action && self.all && self.r.one_in(2) {
            let (op, arg) = match t {
                T::Int => ("ask", T::Int),
                T::Unit => ("tell", T::Str),
                T::Bool => ("look", T::V),
                _ => return None,
            };
            return Some(format!("{}({})", op, self.expr(&arg, d)));
        }
        let part = self.visible().into_iter().any(|(x, _)| x == "part");
        let pure = |f: &&Sig| f.ret == *t && (!f.rec || part) && !f.reports;
        let names: Vec<usize> = self.funs.iter().enumerate().filter(|(_, f)| pure(f)).map(|(k, _)| k).collect();
        if names.is_empty() {
            return None;
        }
        // Itself, if that is possible
        let k = if self.r.one_in(3) { *self.r.pick(&names) } else { names[names.len() - 1] };
        self.calls -= 1;
        let (name, params, rec) = (self.funs[k].name.clone(), self.funs[k].params.clone(), self.funs[k].rec);
        let args: Vec<String> = params.iter().enumerate().map(|(i, t)| if rec && i == 0 { "part".into() } else { self.expr(t, d) }).collect();
        Some(format!("{}({})", name, args.join(", ")))
    }

    /// Part of a larger value
    fn part(&mut self, t: &T, d: usize) -> Option<String> {
        Some(match t {
            T::Int => format!("({}).a", self.expr(&T::R, d)),
            T::Str => format!("({}).s", self.expr(&T::R, d)),
            T::V => format!("({}).v", self.expr(&T::R, d)),
            T::Loc => format!("loc_of({})", self.expr(&T::V, d)),
            T::Opt(v) if [T::Int, T::Str, T::Bool].contains(v) => {
                let m = T::Map(Box::new(T::Str), v.clone());
                format!("map_get({}, {})", self.expr(&m, d), self.expr(&T::Str, d))
            }
            _ => return None,
        })
    }

    /// What makes a value of just this type
    fn special(&mut self, t: &T, d: usize) -> String {
        match t {
            T::Int if self.r.one_in(8) => match self.r.below(3) {
                0 => format!("parse_int({}, base: {})", self.expr(&T::Str, d), [2, 10, 16, 36][self.r.below(4)]),
                1 => format!("parse_int({}, base: ({} & 63))", self.expr(&T::Str, d), self.expr(t, d)),
                _ => format!("len({})", self.typed(&T::Str, d)),
            },
            T::Int => match self.r.below(12) {
                0 => format!("note_int({})", self.expr(t, d)),
                1 => format!("(-{})", self.expr(t, d)),
                2 => format!("(~{})", self.expr(t, d)),
                3 => format!("parse_int({})", self.expr(&T::Str, d)),
                4 => format!("len({})", { let l = T::List(Box::new(self.ty(0))); self.typed(&l, d) }),
                5 => format!("char_code({})", self.expr(&T::Str, d)),
                _ => {
                    let op = *self.r.pick(&["+", "-", "*", "+", "-", "/", "%", "&", "|", "^", "<<", ">>"]);
                    format!("({} {} {})", self.expr(t, d), op, self.expr(t, d))
                }
            },
            T::Bool if self.r.one_in(6) => {
                let u = self.r.pick(&[T::Int, T::Str, T::Bool, T::E]).clone();
                match self.r.below(4) {
                    0 => format!("contains({}, {})", { let l = T::List(Box::new(u.clone())); self.typed(&l, d) }, self.expr(&u, d)),
                    n => format!("{}({}, {})", ["contains", "starts_with", "ends_with"][n - 1], self.typed(&T::Str, d), self.expr(&T::Str, d)),
                }
            }
            T::Bool => match self.r.below(8) {
                7 => format!("same_start({}, {})", self.expr(&T::Loc, d), self.expr(&T::Loc, d)),
                0 => format!("note_bool({})", self.expr(t, d)),
                1 => format!("(!{})", self.expr(t, d)),
                2 | 3 => format!("({} {} {})", self.expr(t, d), self.r.pick(&["&&", "||"]), self.expr(t, d)),
                4 => format!("({} {} {})", self.expr(&T::Int, d), self.r.pick(&["<", "<=", ">", ">="]), self.expr(&T::Int, d)),
                _ => {
                    let u = self.r.pick(&[T::Int, T::Str, T::Bool, T::E]).clone();
                    format!("({} {} {})", self.expr(&u, d), self.r.pick(&["==", "!="]), self.expr(&u, d))
                }
            },
            T::Str if self.r.one_in(3) => match self.r.below(7) {
                0 => format!("slice({}, {})", self.expr(t, d), self.expr(&T::Int, d)),
                1 => format!("slice({}, {}, {})", self.expr(t, d), self.expr(&T::Int, d), self.expr(&T::Int, d)),
                2 => format!("replace({}, {}, {})", self.expr(t, d), self.expr(t, d), self.expr(t, d)),
                3 => format!("remove({}, {})", self.expr(t, d), self.expr(t, d)),
                4 => format!("join({}, {})", self.expr(&T::List(Box::new(T::Str)), d), self.expr(t, d)),
                5 => format!("unescape({})", self.expr(t, d)),
                _ => format!("{}({})", self.r.pick(&["trim", "trim_start", "trim_end", "to_lower", "to_upper"]), self.expr(t, d)),
            },
            T::Str => match self.r.below(6) {
                0 => format!("note_str({})", self.expr(t, d)),
                1 => format!("int_to_string({})", self.expr(&T::Int, d)),
                2 => format!("concat({})", self.expr(&T::List(Box::new(T::Str)), d)),
                3 => format!("char_of({})", self.expr(&T::Int, d)),
                _ => format!("({} ++ {})", self.expr(t, d), self.expr(t, d)),
            },
            T::Unit if self.place == Place::Check => match self.r.below(4) {
                0 => format!("({}; {})", self.expr(t, d), self.expr(t, d)),
                _ => {
                    let f = *self.r.pick(&["error", "warning", "none"]);
                    let diagnostic = match self.r.below(4) {
                        0 => format!("Coded({}), ", self.expr(&T::Int, d)),
                        1 => "Plain, ".into(),
                        2 => format!("at({}, Coded({})), ", self.expr(&T::Loc, d), self.expr(&T::Int, d)),
                        _ => String::new(),
                    };
                    let loc = if self.r.one_in(2) { format!(", loc: {}", self.expr(&T::Loc, d)) } else { String::new() };
                    format!("{}({}{}{})", f, diagnostic, self.expr(&T::Str, d), loc)
                }
            },
            T::Unit => format!("note({})", self.expr(&T::Int, d)),
            T::Loc | T::E => self.leaf(t),
            T::V => match self.r.below(7) {
                0 | 1 => format!("A({})", self.expr(&T::Int, d)),
                2 => format!("B({}, {})", self.expr(&T::Str, d), self.expr(t, d)),
                3 => format!("N {{ loc: {}, n: {} }}", self.expr(&T::Loc, d), self.expr(&T::Int, d)),
                4 => format!("M {{ xs: {}, e: {} }}", self.expr(&T::List(Box::new(T::Int)), d), self.expr(&T::E, d)),
                _ => format!("at({}, {})", self.expr(&T::Loc, d), self.expr(t, d)),
            },
            T::R if self.r.one_in(2) => {
                let (f, u) = self.r.pick(&[("a", T::Int), ("s", T::Str), ("v", T::V)]).clone();
                format!("{{ ({}) with {}: {} }}", self.typed(t, d), f, self.expr(&u, d))
            }
            T::R => format!("R {{ v: {}, a: {}, s: {} }}", self.expr(&T::V, d), self.expr(&T::Int, d), self.expr(&T::Str, d)),
            T::List(_) if self.r.one_in(3) => self.comprehension(t, d),
            T::List(e) => match self.r.below(6) {
                0 => format!("({} ++ {})", self.typed(t, d), self.typed(t, d)),
                1 => format!("reverse({})", self.typed(t, d)),
                2 if **e == T::Str && self.r.one_in(2) => format!("split({}, {})", self.expr(&T::Str, d), self.expr(&T::Str, d)),
                2 if **e == T::Str => format!("chars({})", self.expr(&T::Str, d)),
                2 | 3 => format!("[{}, ..{}]", self.expr(e, d), self.expr(t, d)),
                4 => format!("[{}, {}, ..{}]", self.expr(e, d), self.expr(e, d), self.expr(t, d)),
                _ => format!("[{}]", (0..1 + self.r.below(3)).map(|_| self.expr(e, d)).collect::<Vec<_>>().join(", ")),
            },
            T::Opt(e) if self.r.one_in(4) => format!("{}({})", self.r.pick(&["first", "last"]), self.typed(&T::List(e.clone()), d)),
            T::Opt(e) => format!("Some({})", self.expr(e, d)),
            T::Tup(ts) => format!("({})", ts.iter().map(|t| self.expr(t, d)).collect::<Vec<_>>().join(", ")),
            T::Map(k, v) => match self.r.below(4) {
                0 => format!("map_remove({}, {})", self.typed(t, d), self.expr(k, d)),
                _ => format!("map_set({}, {}, {})", self.typed(t, d), self.expr(k, d), self.expr(v, d)),
            },
        }
    }

    /// `[e | p <- list, condition, ...]`: in it, no operations, reports or calls
    fn comprehension(&mut self, t: &T, d: usize) -> String {
        let T::List(e) = t else { unreachable!("a list") };
        let (place, calls, depth) = (self.place, self.calls, self.env.len());
        let infer = std::mem::replace(&mut self.infer, false);
        (self.place, self.calls) = (Place::Pure, 0);
        let mut quals = vec![];
        for k in 0..1 + self.r.below(3) {
            let u = self.ty(1);
            quals.push(match self.r.below(if k == 0 { 2 } else { 4 }) {
                0 | 1 => {
                    let list = self.typed(&T::List(Box::new(u.clone())), d.min(2));
                    let p = self.pat(&u, 2);
                    format!("{} <- {}", self.name_holes(p, 2), list)
                }
                2 => {
                    let list = self.expr(&u, d.min(2));
                    let p = self.irrefutable(&u, 2);
                    format!("let {}: {} = {}", self.name_holes(p, 2), u, list)
                }
                _ => self.expr(&T::Bool, d.min(2)),
            });
        }
        let one = self.expr(e, d);
        self.env.truncate(depth);
        self.wholes.clear();
        (self.place, self.calls, self.infer) = (place, calls, infer);
        format!("[{} | {}]", one, quals.join(", "))
    }

    /// An expression where nothing else gives its type
    fn typed(&mut self, t: &T, d: usize) -> String {
        let infer = std::mem::replace(&mut self.infer, false);
        let e = self.expr(t, d);
        self.infer = infer;
        format!("(let tmp: {} = {} in tmp)", t, e)
    }

    // ---------------- Patterns ----------------

    fn irrefutable(&mut self, t: &T, depth: usize) -> Vec<Piece> {
        let parts = match t {
            T::Tup(ts) if depth > 0 => ts.iter().map(|t| self.irrefutable(t, depth - 1)).collect(),
            _ => return vec![Piece::Hole(t.clone(), false, None)],
        };
        group("(", parts, ")")
    }

    fn pat(&mut self, t: &T, depth: usize) -> Vec<Piece> {
        if depth == 0 || self.r.one_in(5) {
            return vec![Piece::Hole(t.clone(), false, None)];
        }
        let d = depth - 1;
        if self.r.one_in(6) {
            // `x @ (p)`, `x @ y @ (p)`, ...
            let mut out = vec![Piece::Hole(t.clone(), true, None)];
            while self.r.one_in(2) {
                out.push(Piece::Hole(t.clone(), true, None));
            }
            out.extend(group("(", vec![self.pat(t, d)], ")"));
            return out;
        }
        let text = |s: &str| vec![Piece::Text(s.to_string())];
        match t {
            T::Int => text(["0", "1", "2", "7"][self.r.below(4)]),
            T::Bool => text(["true", "false"][self.r.below(2)]),
            T::Str => text(["\"a\"", "\"b\"", "\"\"", "\"é\""][self.r.below(4)]),
            T::E => text(["P", "Q", "S", "(P | S)"][self.r.below(4)]),
            T::Unit => text("()"),
            T::Loc | T::Map(..) => vec![Piece::Hole(t.clone(), false, None)],
            T::V => match self.r.below(7) {
                0 | 1 => group("A(", vec![self.pat(&T::Int, d)], ")"),
                2 => group("B(", vec![self.pat(&T::Str, d), self.pat(&T::V, d)], ")"),
                3 => group("N { ", vec![[text("n: "), self.pat(&T::Int, d)].concat(), [text("loc: "), self.pat(&T::Loc, d)].concat()], " }"),
                4 => group("M { ", vec![[text("xs: "), self.pat(&T::List(Box::new(T::Int)), d)].concat(), text("..")], " }"),
                5 => text("B(..)"),
                _ => text("Z"),
            },
            T::R => group("R { ", vec![[text("a: "), self.pat(&T::Int, d)].concat(), [text("v: "), self.pat(&T::V, d)].concat(), text("..")], " }"),
            T::List(e) => {
                let mut parts: Vec<Vec<Piece>> = (0..self.r.below(3)).map(|_| self.pat(e, d)).collect();
                if !parts.is_empty() && self.r.one_in(2) {
                    parts.push([text(".."), vec![Piece::Hole(t.clone(), false, None)]].concat());
                }
                group("[", parts, "]")
            }
            T::Opt(_) if self.r.one_in(3) => text("None"),
            T::Opt(e) => group("Some(", vec![self.pat(e, d)], ")"),
            T::Tup(ts) => group("(", ts.iter().map(|t| self.pat(t, d)).collect(), ")"),
        }
    }

    /// Give some of the holes names, which are in scope from here on, and write the pattern
    fn name_holes(&mut self, mut p: Vec<Piece>, share: usize) -> String {
        let mut used: Vec<&str> = vec![];
        self.wholes.clear();
        for x in &mut p {
            if let Piece::Hole(t, whole, name) = x {
                let n = *self.r.pick(&NAMES);
                if self.r.below(share + 1) > 0 && !used.contains(&n) {
                    used.push(n);
                    *name = Some(n.into());
                    self.env.push((n.into(), t.clone()));
                    if *whole {
                        self.wholes.push((n.into(), t.clone()));
                    }
                }
            }
        }
        show(&p)
    }

    /// `p`, or `p | q` with the same variables
    fn alternatives(&mut self, p: Vec<Piece>, t: &T) -> String {
        let from = self.env.len();
        let mut out = self.name_holes(p, 1);
        let vars: Vec<(String, T)> = self.env[from..].to_vec();
        for _ in 0..12 {
            let mut q = self.pat(t, 3);
            let mut found = 0;
            for (x, t) in &vars {
                let mut holes: Vec<&mut Piece> = q.iter_mut().filter(|h| matches!(h, Piece::Hole(u, _, None) if u == t)).collect();
                if !holes.is_empty() {
                    let k = self.r.below(holes.len());
                    if let Piece::Hole(_, _, name) = &mut *holes[k] {
                        *name = Some(x.clone());
                        found += 1;
                    }
                }
            }
            let q = show(&q);
            if found == vars.len() && !out.split(" | ").any(|p| p == q) {
                out.push_str(" | ");
                out.push_str(&q);
                if self.r.one_in(2) {
                    break;
                }
            }
        }
        out
    }
}

fn group(open: &str, parts: Vec<Vec<Piece>>, close: &str) -> Vec<Piece> {
    let mut out = vec![Piece::Text(open.into())];
    for (k, p) in parts.into_iter().enumerate() {
        if k > 0 {
            out.push(Piece::Text(", ".into()));
        }
        out.extend(p);
    }
    out.push(Piece::Text(close.into()));
    out
}

fn show(p: &[Piece]) -> String {
    p.iter()
        .map(|x| match x {
            Piece::Text(s) => s.clone(),
            Piece::Hole(_, false, name) => name.clone().unwrap_or("_".into()),
            Piece::Hole(_, true, name) => name.as_ref().map_or(String::new(), |x| format!("{} @ ", x)),
        })
        .collect()
}
