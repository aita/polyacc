//! Random specs with well-typed Pact code: functions with structural recursion (and now and then one
//! that is not), checks that report, handlers with state, actions, guards. A `match` is now and then
//! not exhaustive. Everything else has to be accepted.

pub struct Rng(pub u64);

impl Rng {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as usize
    }

    /// True once in `n` times
    pub fn once(&mut self, n: usize) -> bool {
        self.below(n) == 0
    }

    pub fn pick<'a, T>(&mut self, xs: &'a [T]) -> &'a T {
        &xs[self.below(xs.len())]
    }
}

/// Texts that the string functions treat differently, or that need care when they are written
pub const TEXTS: &[&str] = &[
    "", "a", "b", "ab", "0", "12", "-7", "-", "007", "-0", "+1", "9223372036854775807", "9223372036854775808", "-9223372036854775808",
    "-9223372036854775809", "1.5", ".5", "5.", ".", "-1.25e3", "+2E-3", "1e400", "1e-400", "-0.0", "1e", "1e+", "0.1", "123456789012345678901234567890",
    "0.30000000000000004", "4.9e-324", "2.4703282292062327e-324", "2.4703282292062328e-324", "1.7976931348623157e308", "1.7976931348623159e308",
    "9007199254740993", "9007199254740992.99999999999999999999", "2.2250738585072011e-308", "é", "😀x", "it's", "\"q\"", "'\"", "back\\slash",
    "\\n\\x41\\u{1F600}", "\\ud83d\\ude00\\u3042", "\\ud83d", "\\u{110000}", "\\q", "\\x4", "0x1.8p3", "ff.8P-2", "1.fffffffffffff8p0", "1p-1075", "3p-1075",
    "1p1024", "Zz9", "aabaab", " \t\u{b}x\u{3000} ", "tab\tnl\ncr\r", "\u{1}\u{7f}", "\u{85}\u{a0}", "٣",
];

#[derive(Clone, Debug, PartialEq)]
enum T {
    Int,
    Float,
    Bool,
    Str,
    Loc,
    Unit,
    Named(usize),
    List(Box<T>),
    Opt(Box<T>),
    Map(Box<T>, Box<T>),
    Tup(Vec<T>),
}

fn list(t: T) -> T {
    T::List(Box::new(t))
}

fn opt(t: T) -> T {
    T::Opt(Box::new(t))
}

struct Ctor {
    name: String,
    args: Vec<T>,
    labels: Option<Vec<String>>,
}

struct Decl {
    name: String,
    /// A record has one constructor, with labels
    ctors: Vec<Ctor>,
    record: bool,
}

const COLOR: usize = 0;
const SHAPE: usize = 1;
const POINT: usize = 2;
const TREE: usize = 3;
const DIAGNOSTIC: usize = 4;
const BOOK: usize = 5;
const SOME: usize = 6;

impl Decl {
    fn new(name: &str, record: bool, ctors: Vec<(&str, Vec<T>, &[&str])>) -> Decl {
        let labels = |ls: &[&str]| (!ls.is_empty()).then(|| ls.iter().map(|l| l.to_string()).collect());
        let ctors = ctors.into_iter().map(|(n, args, ls)| Ctor { name: n.into(), args, labels: labels(ls) }).collect();
        Decl { name: name.into(), ctors, record }
    }

    fn is_enum(&self) -> bool {
        self.name != "Diagnostic" && self.ctors.iter().all(|c| c.args.is_empty())
    }
}

/// What a variable is known to be, for structural recursion: (parameter, whether it is a strict part of it)
type Size = Option<(usize, bool)>;

#[derive(Clone)]
struct Var {
    name: String,
    ty: T,
    size: Size,
    slot: bool,
}

struct Fun {
    params: Vec<T>,
    ret: T,
    reports: bool,
    /// Functions of a group call each other, making the parameter `dec` smaller; others only those of earlier groups
    group: usize,
    dec: usize,
}

/// Where an expression stands
#[derive(Clone, Copy)]
struct At {
    fun: Option<usize>,
    reports: bool,
    /// `$loc` and slots
    action: bool,
    ops: bool,
    /// Every `match` is exhaustive. (Elaboration drops the guards of tokens when there are errors)
    total: bool,
}

/// A pattern: its text around its parts. `None` as the text: a variable
#[derive(Clone)]
enum P {
    Wild,
    Var(String),
    As(String, Box<P>),
    Node(Vec<String>, Vec<P>),
    /// Alternatives inside of a pattern
    Or(Vec<P>),
}

impl P {
    fn show(&self) -> String {
        match self {
            P::Wild => "_".into(),
            P::Var(x) => x.clone(),
            P::As(x, p) => format!("{} @ {}", x, p.show()),
            P::Or(ps) => format!("({})", ps.iter().map(P::show).collect::<Vec<_>>().join(" | ")),
            P::Node(texts, ps) => {
                let mut out = texts[0].clone();
                for (p, t) in ps.iter().zip(&texts[1..]) {
                    out += &p.show();
                    out += t;
                }
                out
            }
        }
    }

    fn binds(&self) -> bool {
        match self {
            P::Wild => false,
            P::Var(_) | P::As(..) => true,
            P::Node(_, ps) | P::Or(ps) => ps.iter().any(P::binds),
        }
    }
}

struct Gen<'r> {
    rng: &'r mut Rng,
    decls: Vec<Decl>,
    funs: Vec<Fun>,
    externs: Vec<(Vec<T>, T)>,
    ops: Vec<(Vec<T>, T)>,
    /// Calls that the body being made may still have
    calls: usize,
    names: usize,
}

fn commas(xs: &[String]) -> String {
    xs.join(", ")
}

impl Gen<'_> {
    fn show(&self, t: &T) -> String {
        match t {
            T::Int => "int".into(),
            T::Float => "float".into(),
            T::Bool => "bool".into(),
            T::Str => "string".into(),
            T::Loc => "loc".into(),
            T::Unit => "()".into(),
            T::Named(i) => self.decls[*i].name.clone(),
            T::List(t) => format!("List<{}>", self.show(t)),
            T::Opt(t) => format!("Option<{}>", self.show(t)),
            T::Map(k, v) => format!("Map<{}, {}>", self.show(k), self.show(v)),
            T::Tup(ts) => format!("({})", commas(&ts.iter().map(|t| self.show(t)).collect::<Vec<_>>())),
        }
    }

    fn ty(&mut self, depth: usize) -> T {
        match self.rng.below(if depth == 0 { 13 } else { 20 }) {
            0..=2 => T::Int,
            3 => T::Float,
            4 | 5 => T::Bool,
            6 | 7 => T::Str,
            8 => T::Loc,
            9 => T::Unit,
            10 => T::Named(COLOR),
            11 => T::Named(*self.rng.pick(&[SHAPE, POINT, TREE, DIAGNOSTIC, BOOK])),
            12 => T::Named(*self.rng.pick(&[SOME, TREE])),
            13..=15 => list(self.ty(depth - 1)),
            16 => opt(self.ty(depth - 1)),
            17 => T::Map(Box::new(self.key()), Box::new(self.ty(depth - 1))),
            _ => T::Tup((0..2 + self.rng.below(2)).map(|_| self.ty(depth - 1)).collect()),
        }
    }

    fn key(&mut self) -> T {
        self.rng.pick(&[T::Int, T::Str, T::Bool, T::Named(COLOR)]).clone()
    }

    fn fresh(&mut self, env: &[Var], taken: &[Var]) -> String {
        // Sometimes a name that hides another
        if !env.is_empty() && self.rng.once(8) {
            let x = self.rng.pick(env).name.clone();
            // (not the state of the handler)
            if x != "st" && !taken.iter().any(|v| v.name == x) {
                return x;
            }
        }
        self.names += 1;
        format!("v{}", self.names)
    }

    fn int(&mut self) -> String {
        match self.rng.below(12) {
            0..=4 => self.rng.below(4).to_string(),
            5 => "(-1)".into(),
            6 => "9223372036854775807".into(),
            7 => "(-9223372036854775807 - 1)".into(),
            8 => self.rng.pick(&["63", "64", "(-64)", "127", "55296", "1114112", "233"]).to_string(),
            _ => (self.rng.below(1 << 31) * self.rng.below(1 << 31)).to_string(),
        }
    }

    /// A position in a string
    fn position(&mut self) -> String {
        self.rng.pick(&["0", "1", "2", "3", "7", "-1", "-2", "-4", "9223372036854775807", "-9223372036854775807"]).to_string()
    }

    fn text(&mut self) -> String {
        let s = self.rng.pick(TEXTS).chars().filter(|c| *c >= ' ' || "\n\t\r".contains(*c));
        let esc = |c: char| match c {
            '"' => "\\\"".to_string(),
            '\\' => "\\\\".into(),
            '\n' => "\\n".into(),
            '\t' => "\\t".into(),
            '\r' => "\\r".into(),
            c => c.to_string(),
        };
        format!("\"{}\"", s.map(esc).collect::<String>())
    }

    /// The expression where nothing says its type
    fn typed(&self, t: &T, e: &str) -> String {
        format!("(let it: {} = {} in it)", self.show(t), e)
    }

    fn many(&mut self, ts: &[T], depth: usize, env: &[Var], at: At) -> Vec<String> {
        ts.iter().map(|t| self.expr(t, depth, env, at)).collect()
    }

    /// A constructor (of type `d`) applied
    fn build(&mut self, d: usize, k: usize, depth: usize, env: &[Var], at: At) -> String {
        let c = &self.decls[d].ctors[k];
        let (name, args, labels) = (c.name.clone(), c.args.clone(), c.labels.clone());
        let es = self.many(&args, depth, env, at);
        match labels {
            _ if es.is_empty() => name,
            None => format!("{}({})", name, commas(&es)),
            Some(ls) => {
                let mut fs: Vec<String> = ls.iter().zip(es).map(|(l, e)| format!("{}: {}", l, e)).collect();
                // In any order
                let k = self.rng.below(fs.len());
                fs.rotate_left(k);
                format!("{} {{ {} }}", name, commas(&fs))
            }
        }
    }

    /// The smallest expression of a type
    fn leaf(&mut self, t: &T, env: &[Var], at: At) -> String {
        match t {
            T::Int => self.int(),
            T::Float => match self.rng.below(3) {
                0 => "0.1".into(),
                1 => format!("{}.{}", self.rng.below(1000), self.rng.below(1 << 30)),
                _ => format!("{}{}.{:020}", self.rng.below(1 << 30), self.rng.below(1 << 30), self.rng.below(1 << 30)),
            },
            T::Bool => (if self.rng.once(2) { "true" } else { "false" }).into(),
            T::Str => self.text(),
            T::Loc if at.action => "$loc".into(),
            T::Loc => "loc_of(Circle(Red, true))".into(),
            T::Unit => "()".into(),
            T::Named(d) => {
                let d = *d;
                // The first constructor is never recursive
                let k = if self.decls[d].is_enum() { self.rng.below(self.decls[d].ctors.len()) } else { 0 };
                self.build(d, k, 0, env, at)
            }
            T::List(_) => "[]".into(),
            T::Opt(_) => "None".into(),
            T::Map(..) => "map_empty()".into(),
            T::Tup(ts) => format!("({})", commas(&ts.iter().map(|t| self.leaf(t, env, at)).collect::<Vec<_>>())),
        }
    }

    /// The variables that the innermost bindings leave visible
    fn visible(env: &[Var], ok: impl Fn(&Var) -> bool) -> Vec<&Var> {
        (0..env.len()).filter(|&i| ok(&env[i]) && !env[i + 1..].iter().any(|v| v.name == env[i].name)).map(|i| &env[i]).collect()
    }

    fn call(&mut self, t: &T, depth: usize, env: &[Var], at: At) -> Option<String> {
        if self.calls == 0 {
            return None;
        }
        let group = at.fun.map_or(usize::MAX, |f| self.funs[f].group);
        let parts = |f: &Fun, dec: usize| Self::visible(env, |v| v.ty == f.params[f.dec] && v.size == Some((dec, true))).into_iter().cloned().collect::<Vec<_>>();
        let mut found: Vec<(usize, Vec<Var>)> = Vec::new();
        for (g, f) in self.funs.iter().enumerate() {
            if f.ret != *t || f.reports && !at.reports || f.group > group {
                continue;
            }
            if f.group < group {
                found.push((g, vec![]));
            } else {
                let vs = parts(f, self.funs[at.fun.unwrap()].dec);
                if !vs.is_empty() {
                    // Recursion is what is wanted most
                    (0..4).for_each(|_| found.push((g, vs.clone())));
                }
            }
        }
        if found.is_empty() {
            return None;
        }
        self.calls -= 1;
        let (g, vs) = self.rng.pick(&found).clone();
        let mut args = self.many(&self.funs[g].params.clone(), depth - 1, env, at);
        if !vs.is_empty() {
            let f = &self.funs[g];
            // Now and then one that is not smaller: another name of a parameter, or a part of another one
            let other: Vec<Var> = Self::visible(env, |v| v.ty == f.params[f.dec] && v.size.is_some()).into_iter().cloned().collect();
            let v = if self.rng.once(3) { self.rng.pick(&other) } else { self.rng.pick(&vs) }.name.clone();
            args[self.funs[g].dec] = if self.rng.once(8) { format!("trace({})", v) } else { v };
        }
        Some(format!("f{}({})", g, commas(&args)))
    }

    fn expr(&mut self, t: &T, depth: usize, env: &[Var], at: At) -> String {
        let vars: Vec<String> = Self::visible(env, |v| v.ty == *t).iter().map(|v| v.name.clone()).collect();
        if !vars.is_empty() && self.rng.below(depth + 3) < 2 {
            return self.rng.pick(&vars).clone();
        }
        if depth == 0 {
            return self.leaf(t, env, at);
        }
        let d = depth - 1;
        match self.rng.below(24) {
            0 | 1 => return format!("(if {} then {} else {})", self.expr(&T::Bool, d, env, at), self.expr(t, d, env, at), self.expr(t, d, env, at)),
            2..=5 => return self.matching(t, depth, env, at),
            6 | 7 => {
                let u = self.ty(1);
                let e = self.expr(&u, d, env, at);
                let mut bound = vec![];
                let p = self.irrefutable(&u, None, env, &mut bound);
                let inner = [env, &bound].concat();
                return format!("(let {}: {} = {} in {})", p, self.show(&u), e, self.expr(t, d, &inner, at));
            }
            8..=11 => {
                if let Some(c) = self.call(t, depth, env, at) {
                    return c;
                }
            }
            12 if self.rng.once(3) => {
                let message = self.expr(&T::Str, d, env, at);
                return if self.rng.once(2) { format!("fail({}, loc: {})", message, self.expr(&T::Loc, d, env, at)) } else { format!("fail({})", message) };
            }
            13 => return format!("trace({})", self.expr(t, d, env, at)),
            14 => {
                let xs: Vec<usize> = (0..self.externs.len()).filter(|&i| self.externs[i].1 == *t).collect();
                if !xs.is_empty() {
                    let i = *self.rng.pick(&xs);
                    let args = self.many(&self.externs[i].0.clone(), d, env, at);
                    return format!("x{}({})", i, commas(&args));
                }
            }
            15 | 16 if at.ops => {
                let xs: Vec<usize> = (0..self.ops.len()).filter(|&i| self.ops[i].1 == *t).collect();
                if !xs.is_empty() {
                    let i = *self.rng.pick(&xs);
                    let args = self.many(&self.ops[i].0.clone(), d, env, at);
                    return format!("o{}({})", i, commas(&args));
                }
            }
            17 => {
                // A sequence
                let u = self.expr(&T::Unit, d, env, at);
                return format!("({}; {})", u, self.expr(t, d, env, at));
            }
            18 if *t != T::Unit => {
                let k = self.key();
                let m = T::Map(Box::new(k.clone()), Box::new(t.clone()));
                let m = self.expr(&m, d, env, at).to_string();
                let m = self.typed(&T::Map(Box::new(k.clone()), Box::new(t.clone())), &m);
                return format!("(match map_get({}, {}) with | None -> {} | Some(got) -> got)", m, self.expr(&k, d, env, at), self.expr(t, d, env, at));
            }
            19 => {
                // A field
                let mut found = vec![];
                for (i, c) in self.decls.iter().enumerate().filter(|(_, c)| c.record) {
                    let c = &c.ctors[0];
                    found.extend(c.args.iter().zip(c.labels.as_ref().unwrap()).filter(|(u, _)| *u == t).map(|(_, l)| (i, l.clone())));
                }
                if !found.is_empty() {
                    let (i, l) = self.rng.pick(&found).clone();
                    let e = self.expr(&T::Named(i), d, env, at);
                    return format!("({}).{}", self.typed(&T::Named(i), &e), l);
                }
            }
            _ => {}
        }
        self.own(t, depth, env, at)
    }

    /// An expression of a form that makes values of the type
    fn own(&mut self, t: &T, depth: usize, env: &[Var], at: At) -> String {
        let d = depth - 1;
        match t {
            T::Int if self.rng.once(8) => match self.rng.below(3) {
                0 => format!("len({})", { let e = self.expr(&T::Str, d, env, at); self.typed(&T::Str, &e) }),
                1 => format!("parse_int({}, base: {})", self.expr(&T::Str, d, env, at), self.rng.pick(&[2, 8, 10, 16, 36])),
                _ => format!("parse_int({}, base: ({} & 63))", self.expr(&T::Str, d, env, at), self.expr(t, d, env, at)),
            },
            T::Int => match self.rng.below(12) {
                0 => self.int(),
                1..=6 => {
                    let op = *self.rng.pick(&["+", "-", "*", "/", "%", "<<", ">>", "&", "|", "^"]);
                    // A `|` would start an arm outside of parentheses
                    format!("({} {} {})", self.expr(t, d, env, at), op, self.expr(t, d, env, at))
                }
                7 => format!("({}{})", self.rng.pick(&["-", "~"]), self.expr(t, d, env, at)),
                8 => format!("parse_int({})", self.expr(&T::Str, d, env, at)),
                9 => format!("char_code({})", self.expr(&T::Str, d, env, at)),
                _ => {
                    let u = list(self.ty(0));
                    let e = self.expr(&u, d, env, at);
                    format!("len({})", self.typed(&u, &e))
                }
            },
            T::Float if self.rng.once(2) => match self.rng.below(2) {
                0 => format!("int_to_float({})", self.expr(&T::Int, d, env, at)),
                _ => format!("parse_float({}, base: 16)", self.expr(&T::Str, d, env, at)),
            },
            T::Float => format!("parse_float({})", self.expr(&T::Str, d, env, at)),
            T::Bool if self.rng.once(6) => {
                let f = *self.rng.pick(&["contains", "starts_with", "ends_with"]);
                let e = self.expr(&T::Str, d, env, at);
                format!("{}({}, {})", f, self.typed(&T::Str, &e), self.expr(&T::Str, d, env, at))
            }
            T::Bool => match self.rng.below(9) {
                8 => format!("same_start({}, {})", self.expr(&T::Loc, d, env, at), self.expr(&T::Loc, d, env, at)),
                0 => format!("(!{})", self.expr(t, d, env, at)),
                1 | 2 => format!("({} {} {})", self.expr(t, d, env, at), self.rng.pick(&["&&", "||"]), self.expr(t, d, env, at)),
                3 | 4 => format!("({} {} {})", self.expr(&T::Int, d, env, at), self.rng.pick(&["<", "<=", ">", ">="]), self.expr(&T::Int, d, env, at)),
                _ => {
                    let u = self.rng.pick(&[T::Int, T::Float, T::Bool, T::Str, T::Unit, T::Named(COLOR)]).clone();
                    let e = self.expr(&u, d, env, at);
                    format!("({} {} {})", self.typed(&u, &e), self.rng.pick(&["==", "!="]), self.expr(&u, d, env, at))
                }
            },
            T::Str if self.rng.once(2) => match self.rng.below(7) {
                0 | 1 => format!("slice({}, {}, {})", self.expr(t, d, env, at), self.position(), self.position()),
                2 => format!("replace({}, {}, {})", self.expr(t, d, env, at), self.expr(t, d, env, at), self.expr(t, d, env, at)),
                3 => format!("join({}, {})", self.expr(&list(T::Str), d, env, at), self.expr(t, d, env, at)),
                4 => format!("unescape({})", self.expr(t, d, env, at)),
                5 => format!("float_to_string({})", self.expr(&T::Float, d, env, at)),
                _ => format!("{}({})", self.rng.pick(&["trim", "trim_start", "trim_end", "to_lower", "to_upper"]), self.expr(t, d, env, at)),
            },
            T::Str => match self.rng.below(6) {
                0 => self.text(),
                1 | 2 => format!("({} ++ {})", self.expr(t, d, env, at), self.expr(t, d, env, at)),
                3 => format!("concat({})", self.expr(&list(T::Str), d, env, at)),
                4 => format!("int_to_string({})", self.expr(&T::Int, d, env, at)),
                _ => format!("char_of({})", self.expr(&T::Int, d, env, at)),
            },
            T::Loc => {
                let slots = Self::visible(env, |v| v.slot);
                if at.action && !slots.is_empty() && self.rng.once(2) {
                    return format!("$loc({})", self.rng.pick(&slots).name);
                }
                let u = T::Named(*self.rng.pick(&[SHAPE, TREE, DIAGNOSTIC]));
                let e = self.expr(&u, d, env, at);
                format!("loc_of({})", self.typed(&u, &e))
            }
            T::Unit if at.reports => {
                let mut args = vec![self.expr(&T::Str, d, env, at)];
                if !self.rng.once(3) {
                    args.insert(0, self.expr(&T::Named(DIAGNOSTIC), d, env, at));
                }
                if self.rng.once(2) {
                    args.push(format!("loc: {}", self.expr(&T::Loc, d, env, at)));
                }
                format!("{}({})", self.rng.pick(&["error", "warning", "none"]), commas(&args))
            }
            T::Unit => "()".into(),
            T::Named(i) => {
                let i = *i;
                let decl = &self.decls[i];
                if !decl.record && !decl.is_enum() && self.rng.once(3) {
                    return format!("at({}, {})", self.expr(&T::Loc, d, env, at), self.expr(t, d, env, at));
                }
                if decl.record && self.rng.once(3) {
                    let c = &decl.ctors[0];
                    let k = self.rng.below(c.args.len());
                    let (l, u) = (c.labels.as_ref().unwrap()[k].clone(), c.args[k].clone());
                    return format!("{{ {} with {}: {} }}", self.expr(t, d, env, at), l, self.expr(&u, d, env, at));
                }
                let k = self.rng.below(decl.ctors.len());
                self.build(i, k, d, env, at)
            }
            T::List(u) if **u == T::Str && self.rng.once(2) => {
                let by = if self.rng.once(2) { self.expr(u, d, env, at) } else { ["\"a\"", "\"-\"", "\".\""][self.rng.below(3)].into() };
                format!("split({}, {})", self.expr(u, d, env, at), by)
            }
            T::List(u) => match self.rng.below(8) {
                0 => "[]".into(),
                1..=3 => format!("[{}]", commas(&(0..1 + self.rng.below(3)).map(|_| self.expr(u, d, env, at)).collect::<Vec<_>>())),
                4 | 5 => format!("[{}, ..{}]", self.expr(u, d, env, at), self.expr(t, d, env, at)),
                6 => format!("reverse({})", self.expr(t, d, env, at)),
                _ if **u == T::Str && self.rng.once(2) => format!("chars({})", self.expr(&T::Str, d, env, at)),
                _ => {
                    let e = format!("{} ++ {}", self.expr(t, d, env, at), self.expr(t, d, env, at));
                    self.typed(t, &e)
                }
            },
            T::Opt(u) => match self.rng.below(5) {
                0 => "None".into(),
                1 | 2 => {
                    let k = self.key();
                    let m = T::Map(Box::new(k.clone()), u.clone());
                    let e = self.expr(&m, d, env, at);
                    format!("map_get({}, {})", self.typed(&m, &e), self.expr(&k, d, env, at))
                }
                _ => format!("Some({})", self.expr(u, d, env, at)),
            },
            T::Map(k, v) => match self.rng.below(6) {
                0 => "map_empty()".into(),
                1 => format!("map_remove({}, {})", self.expr(t, d, env, at), self.expr(k, d, env, at)),
                _ => format!("map_set({}, {}, {})", self.expr(t, d, env, at), self.expr(k, d, env, at), self.expr(v, d, env, at)),
            },
            T::Tup(ts) => format!("({})", commas(&self.many(ts, d, env, at))),
        }
    }

    // ---------------- Patterns ----------------

    fn irrefutable(&mut self, t: &T, size: Size, env: &[Var], out: &mut Vec<Var>) -> String {
        match t {
            T::Tup(ts) if !self.rng.once(3) => {
                let ps: Vec<String> = ts.iter().map(|t| self.irrefutable(t, size.map(|s| (s.0, true)), env, out)).collect();
                format!("({})", commas(&ps))
            }
            _ if self.rng.once(6) => "_".into(),
            _ => {
                let name = self.fresh(env, out);
                out.push(Var { name: name.clone(), ty: t.clone(), size, slot: false });
                name
            }
        }
    }

    fn pattern(&mut self, t: &T, depth: usize, size: Size, env: &[Var], out: &mut Vec<Var>) -> P {
        let p = self.simple(t, depth, size, env, out);
        if depth > 0 && self.rng.once(10) {
            let other = self.alternative(&p);
            return P::Or(vec![p, other]);
        }
        p
    }

    /// A pattern that is not `p | q` itself
    fn simple(&mut self, t: &T, depth: usize, size: Size, env: &[Var], out: &mut Vec<Var>) -> P {
        let k = self.rng.below(12);
        if depth == 0 || k < 3 {
            if k == 0 || depth == 0 && self.rng.once(2) {
                return P::Wild;
            }
            let name = self.fresh(env, out);
            out.push(Var { name: name.clone(), ty: t.clone(), size, slot: false });
            return P::Var(name);
        }
        if k == 3 {
            let name = self.fresh(env, out);
            out.push(Var { name: name.clone(), ty: t.clone(), size, slot: false });
            return P::As(name, Box::new(self.pattern(t, depth - 1, size, env, out)));
        }
        let part = size.map(|s| (s.0, true));
        let d = depth - 1;
        let atom = |s: String| P::Node(vec![s], vec![]);
        match t {
            T::Int => atom(self.rng.pick(&["0", "1", "2", "63"]).to_string()),
            T::Str => atom(self.text()),
            T::Bool => atom((if self.rng.once(2) { "true" } else { "false" }).into()),
            T::Unit => atom("()".into()),
            T::Named(i) => {
                let c = self.rng.below(self.decls[*i].ctors.len());
                let c = &self.decls[*i].ctors[c];
                let (name, args, labels) = (c.name.clone(), c.args.clone(), c.labels.clone());
                if args.is_empty() {
                    return atom(name);
                }
                if labels.is_none() && self.rng.once(8) {
                    return atom(format!("{}(..)", name));
                }
                let ps: Vec<P> = args.iter().map(|t| self.pattern(t, d, part, env, out)).collect();
                match labels {
                    None => {
                        let mut texts = vec![format!("{}(", name)];
                        texts.extend((1..ps.len()).map(|_| ", ".to_string()));
                        texts.push(")".into());
                        P::Node(texts, ps)
                    }
                    Some(ls) => {
                        let mut texts = vec![format!("{} {{ {}: ", name, ls[0])];
                        texts.extend(ls[1..].iter().map(|l| format!(", {}: ", l)));
                        texts.push(" }".into());
                        P::Node(texts, ps)
                    }
                }
            }
            T::Tup(ts) => {
                let ps: Vec<P> = ts.iter().map(|t| self.pattern(t, d, part, env, out)).collect();
                let mut texts = vec!["(".to_string()];
                texts.extend((1..ps.len()).map(|_| ", ".to_string()));
                texts.push(")".into());
                P::Node(texts, ps)
            }
            T::List(_) if k < 6 => atom("[]".into()),
            T::List(u) => {
                let n = 1 + self.rng.below(2);
                let mut ps: Vec<P> = (0..n).map(|_| self.pattern(u, d, part, env, out)).collect();
                let mut texts = vec!["[".to_string()];
                texts.extend((1..n).map(|_| ", ".to_string()));
                if self.rng.once(4) {
                    texts.push("]".into());
                } else {
                    let name = self.fresh(env, out);
                    out.push(Var { name: name.clone(), ty: t.clone(), size: part, slot: false });
                    ps.push(P::Var(name));
                    texts.push(", ..".into());
                    texts.push("]".into());
                }
                P::Node(texts, ps)
            }
            T::Opt(_) if k < 6 => atom("None".into()),
            T::Opt(u) => P::Node(vec!["Some(".into(), ")".into()], vec![self.pattern(u, d, part, env, out)]),
            T::Float | T::Loc | T::Map(..) => P::Wild,
        }
    }

    /// Another pattern with the same variables: some parts without variables are others
    fn alternative(&mut self, p: &P) -> P {
        match p {
            P::Or(ps) => P::Or(ps.iter().map(|q| self.alternative(q)).collect()),
            P::Node(texts, ps) if p.binds() => P::Node(texts.clone(), ps.iter().map(|q| self.alternative(q)).collect()),
            P::As(x, q) => P::As(x.clone(), Box::new(self.alternative(q))),
            P::Node(texts, _) => match texts[0].as_str() {
                "true" => P::Node(vec!["false".into()], vec![]),
                "false" => P::Node(vec!["true".into()], vec![]),
                "Red" | "Green" | "Blue" => P::Node(vec![self.rng.pick(&["Red", "Green", "Blue"]).to_string()], vec![]),
                "0" | "1" | "2" | "63" => P::Node(vec![self.rng.pick(&["0", "1", "2"]).to_string()], vec![]),
                _ => P::Wild,
            },
            p => p.clone(),
        }
    }

    fn matching(&mut self, t: &T, depth: usize, env: &[Var], at: At) -> String {
        let d = depth - 1;
        // Variables, alone or as a tuple, or any expression
        let vars: Vec<Var> = Self::visible(env, |v| !matches!(v.ty, T::Float | T::Loc | T::Map(..) | T::Unit)).into_iter().cloned().collect();
        let mut scruts: Vec<(String, T, Size)> = vec![];
        if !vars.is_empty() && !self.rng.once(5) {
            // Those that recursion can use first
            let sized: Vec<&Var> = vars.iter().filter(|v| v.size.is_some()).collect();
            for _ in 0..1 + self.rng.below(5) / 3 {
                let v = if !sized.is_empty() && !self.rng.once(4) { *self.rng.pick(&sized) } else { self.rng.pick(&vars) };
                scruts.push((v.name.clone(), v.ty.clone(), v.size));
            }
            if let (Some(f), [s, ..]) = (at.fun, &mut scruts[..]) {
                let dec = self.funs[f].dec;
                if let (true, Some(v)) = (self.rng.once(2), vars.iter().find(|v| v.size == Some((dec, false)))) {
                    *s = (v.name.clone(), v.ty.clone(), v.size);
                }
            }
        } else {
            let u = self.ty(1);
            let e = self.expr(&u, d, env, at);
            scruts.push((self.typed(&u, &e), u, None));
        }
        let names: Vec<String> = scruts.iter().map(|s| s.0.clone()).collect();
        let single = scruts.len() == 1;
        let mut out = format!("(match {} with", if single { names[0].clone() } else { format!("({})", commas(&names)) });
        let guards = At { ops: false, reports: false, ..at };
        for _ in 0..1 + self.rng.below(3) {
            let mut bound = vec![];
            let ps: Vec<P> = scruts.iter().map(|(_, u, size)| self.pattern(u, 2, *size, env, &mut bound)).collect();
            // Names for a tuple as a whole
            let mut whole = String::new();
            while !single && self.rng.once(5) {
                let name = self.fresh(env, &bound);
                whole += &format!("{} @ ", name);
                bound.push(Var { name, ty: T::Tup(scruts.iter().map(|s| s.1.clone()).collect()), size: None, slot: false });
            }
            let show = |ps: &[P]| {
                let ps: Vec<String> = ps.iter().map(P::show).collect();
                if single { ps[0].clone() } else { format!("{}({})", whole, commas(&ps)) }
            };
            out += &format!(" | {}", show(&ps));
            while self.rng.once(5) {
                let other: Vec<P> = ps.iter().map(|p| self.alternative(p)).collect();
                out += &format!(" | {}", show(&other));
            }
            let inner = [env, &bound].concat();
            if self.rng.once(3) {
                out += &format!(" if {}", self.expr(&T::Bool, d, &inner, guards));
            }
            out += &format!(" -> {}", self.expr(t, d, &inner, at));
        }
        if at.total || !self.rng.once(120) {
            out += &format!(" | _ -> {}", self.expr(t, d, env, at));
        }
        out + ")"
    }
}

/// A random spec
pub fn spec(rng: &mut Rng) -> String {
    let int = || T::Int;
    let mut decls = vec![
        Decl::new("Color", false, vec![("Red", vec![], &[]), ("Green", vec![], &[]), ("Blue", vec![], &[])]),
        Decl::new(
            "Shape",
            false,
            vec![
                ("Dot", vec![], &[]),
                ("Circle", vec![T::Named(COLOR), T::Bool], &[]),
                ("Rect", vec![int(), opt(T::Named(SHAPE))], &["w", "inner"]),
                ("Mark", vec![int(), T::Loc], &["n", "loc"]),
            ],
        ),
        Decl::new("Point", true, vec![("Point", vec![T::Bool, T::Named(COLOR)], &["on", "color"])]),
        Decl::new("Tree", false, vec![("Leaf", vec![], &[]), ("Node", vec![T::Named(TREE), int(), T::Named(TREE)], &[]), ("Many", vec![list(T::Named(TREE))], &[])]),
        Decl::new("Diagnostic", false, vec![("Bad", vec![], &[]), ("Worse", vec![int()], &[]), ("Odd", vec![T::Str, opt(T::Named(TREE))], &["s", "tree"])]),
        Decl::new("Book", true, vec![("Book", vec![T::Map(Box::new(T::Str), Box::new(int())), list(T::Named(SHAPE)), int()], &["names", "shapes", "size"])]),
    ];
    decls.push(Decl { name: "Some_".into(), ctors: vec![], record: false });
    let mut g = Gen { rng, decls, funs: vec![], externs: vec![], ops: vec![], calls: 0, names: 0 };
    // One type is another in each program
    for k in 0..1 + g.rng.below(4) {
        let n = g.rng.below(4);
        let args: Vec<T> = (0..n).map(|_| g.ty(1)).map(|t| if k == 0 { int() } else { t }).collect();
        let labels = (n > 0 && g.rng.once(3)).then(|| (0..n).map(|i| if i == 0 && args[0] == T::Loc { "loc".into() } else { format!("a{}", i) }).collect());
        g.decls[SOME].ctors.push(Ctor { name: format!("S{}", k), args, labels });
    }
    if g.decls[SOME].is_enum() {
        // (so that `loc_of` works on it)
        g.decls[SOME].ctors[0].args.push(int());
        g.decls[SOME].ctors[0].labels = None;
    }
    let mut out = String::from("grammar T\n");
    for (i, d) in g.decls.iter().enumerate() {
        let fields = |c: &Ctor| match &c.labels {
            _ if c.args.is_empty() => String::new(),
            None => format!("({})", commas(&c.args.iter().map(|t| g.show(t)).collect::<Vec<_>>())),
            Some(ls) => format!(" {{ {} }}", commas(&ls.iter().zip(&c.args).map(|(l, t)| format!("{}: {}", l, g.show(t))).collect::<Vec<_>>())),
        };
        if i == DIAGNOSTIC {
            d.ctors.iter().for_each(|c| out += &format!("diagnostic {}{}\n", c.name, fields(c)));
        } else if d.record {
            out += &format!("type {} ={}\n", d.name, fields(&d.ctors[0]));
        } else {
            out += &format!("type {} = | {}\n", d.name, d.ctors.iter().map(|c| c.name.clone() + &fields(c)).collect::<Vec<_>>().join(" | "));
        }
    }
    out += "token NUM(int) = /[0-9]+/ -> parse_int($text)\ntoken WORD(string) = /[a-z]+/\ntoken \"A0\" \"A1\" \"A2\" \"B0\" \"B1\"\nskip / /\nstart s\n";
    for i in 0..3 {
        let params: Vec<T> = (0..1 + g.rng.below(2)).map(|_| g.ty(1)).collect();
        let ret = g.ty(1);
        out += &format!("extern x{}({}) -> {}\n", i, commas(&params.iter().map(|t| g.show(t)).collect::<Vec<_>>()), g.show(&ret));
        g.externs.push((params, ret));
    }

    // Functions
    let n = 2 + g.rng.below(6);
    let mut group = 0;
    // What the recursion of a group goes down along
    let mut along: Vec<T> = vec![];
    for i in 0..n {
        if i == 0 || !g.rng.once(3) {
            group += 1;
            along = match g.rng.below(4) {
                0 => vec![T::Named(TREE), list(T::Named(TREE))],
                1 => vec![T::Named(SHAPE), opt(T::Named(SHAPE))],
                _ => vec![list(g.ty(1))],
            };
        }
        let mut params: Vec<T> = (0..1 + g.rng.below(3)).map(|_| g.ty(1)).collect();
        let dec = g.rng.below(params.len());
        params[dec] = g.rng.pick(&along).clone();
        // The functions of a group more often have the same type
        let ret = match g.funs.last() {
            Some(f) if f.group == group && !g.rng.once(3) => f.ret.clone(),
            _ => g.ty(1),
        };
        let reports = g.rng.once(3);
        let ret = if reports && g.rng.once(2) { T::Unit } else { ret };
        g.funs.push(Fun { params, ret, reports, group, dec });
    }
    for i in 0..n {
        let env: Vec<Var> =
            g.funs[i].params.iter().enumerate().map(|(j, t)| Var { name: format!("p{}", j), ty: t.clone(), size: Some((j, false)), slot: false }).collect();
        let ret = g.funs[i].ret.clone();
        let at = At { fun: Some(i), reports: g.funs[i].reports, action: false, ops: false, total: false };
        g.calls = 3;
        let body = if g.rng.once(4) { g.expr(&ret, 4, &env, at) } else { g.matching(&ret, 4, &env, at) };
        out += &format!("fn f{}({}) -> {} = {}\n", i, commas(&env.iter().map(|v| format!("{}: {}", v.name, g.show(&v.ty))).collect::<Vec<_>>()), g.show(&ret), body);
    }

    // A handler
    let state = g.ty(2);
    let ops: Vec<(Vec<T>, T)> = (0..1 + g.rng.below(3)).map(|_| ((0..g.rng.below(3)).map(|_| g.ty(1)).collect(), g.ty(1))).collect();
    let sig = |g: &Gen, i: usize, o: &(Vec<T>, T)| format!(" | o{}({}) -> {}", i, commas(&o.0.iter().map(|t| g.show(t)).collect::<Vec<_>>()), g.show(&o.1));
    out += &format!("effect Fx ={}\n", ops.iter().enumerate().map(|(i, o)| sig(&g, i, o)).collect::<String>());
    let pure = At { fun: None, reports: false, action: false, ops: false, total: false };
    g.calls = 2;
    let init = g.expr(&state, 2, &[], pure);
    out += &format!("handler Hx(st: {} = {}) : Fx =\n", g.show(&state), init);
    let mut order: Vec<usize> = (0..ops.len()).collect();
    order.reverse();
    for i in order {
        let (params, ret) = &ops[i];
        let mut env = vec![Var { name: "st".into(), ty: state.clone(), size: None, slot: false }];
        env.extend(params.iter().enumerate().map(|(j, t)| Var { name: format!("a{}", j), ty: t.clone(), size: None, slot: false }));
        g.calls = 2;
        // The result, with none, one or two changes of the state before it, or one in a branch
        let result = g.expr(ret, 3, &env, pure);
        let body = match g.rng.below(5) {
            0 => format!("({})", result),
            1 | 2 => format!("st := ({}); ({})", g.expr(&state, 3, &env, pure), result),
            3 => format!("st := ({}); st := ({}); ({})", g.expr(&state, 2, &env, pure), g.expr(&state, 2, &env, pure), result),
            _ => format!("(if {} then st := ({}) else ()); ({})", g.expr(&T::Bool, 2, &env, pure), g.expr(&state, 2, &env, pure), result),
        };
        out += &format!("  | o{}({}) -> {}\n", i, commas(&env[1..].iter().map(|v| v.name.clone()).collect::<Vec<_>>()), body);
    }
    g.ops = ops;

    // Rules: a symbol, a token and the rule `r` as slots
    let (s, r) = (g.ty(1), g.ty(1));
    let action = At { fun: None, reports: false, action: true, ops: true, total: false };
    for (rule, t, alts) in [("s", &s, ["A0", "A1", "A2"].as_slice()), ("r", &r, &["B0", "B1"])] {
        out += &format!("rule {} =", rule);
        for (k, a) in alts.iter().enumerate() {
            let mut env = vec![Var { name: "n".into(), ty: T::Int, size: None, slot: true }];
            let mut rhs = format!("\"{}\" n=NUM", a);
            if k != 1 {
                let guard = if k == 2 { format!(" if {}", g.expr(&T::Bool, 2, &[Var { name: "w".into(), ty: T::Str, size: None, slot: true }], At { total: true, ..action })) } else { String::new() };
                rhs += &format!(" w=WORD{}", guard);
                env.push(Var { name: "w".into(), ty: T::Str, size: None, slot: true });
            }
            if rule == "s" && k != 1 {
                rhs += " x=r";
                env.push(Var { name: "x".into(), ty: r.clone(), size: None, slot: true });
            }
            g.calls = 3;
            let e = g.expr(t, 4, &env, action);
            out += &format!("\n  | {} -> {}", rhs, g.typed(t, &e));
        }
        out += "\n";
    }
    out
}
