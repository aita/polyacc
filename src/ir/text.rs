//! The action IR as text (`polypact ir --code`), for reading. One line per statement; the names of
//! variables are those of `Fun::vars`.

use super::code::*;
use std::fmt::Write as _;

/// All functions of the code, and what each production does
pub fn code(c: &Code) -> String {
    let mut out = String::new();
    for h in &c.handlers {
        let _ = writeln!(out, "handler {} state {}: {}\n", h.name, h.state_name, c.types.show(h.state));
    }
    for (k, a) in c.actions.iter().enumerate() {
        if !matches!(a, ProdAction::Run(_)) {
            let _ = writeln!(out, "production {}: {}", k, match a {
                ProdAction::Accept => "accept".to_string(),
                ProdAction::Pick(j) => format!("pick {}", j),
                ProdAction::BuilderNil => "builder of nothing".into(),
                ProdAction::BuilderOne => "builder of 0".into(),
                ProdAction::BuilderPush { list, elem } => format!("builder {} and {}", list, elem),
                ProdAction::Freeze => "list of builder 0".into(),
                ProdAction::Run(_) => unreachable!(),
            });
        }
    }
    for k in 0..c.funs.len() {
        out.push('\n');
        let users: Vec<String> =
            c.actions.iter().enumerate().filter(|(_, a)| **a == ProdAction::Run(FunId(k as u32))).map(|(p, _)| p.to_string()).collect();
        if !users.is_empty() {
            let _ = writeln!(out, "// production {}", users.join(", "));
        }
        out.push_str(&fun(c, FunId(k as u32)));
    }
    out
}

/// One function
pub fn fun(c: &Code, id: FunId) -> String {
    let f = c.fun(id);
    let mut t = Text { c, f, out: String::new(), indent: 0 };
    t.head(id);
    t.indent = 1;
    t.block(&f.body);
    t.out
}

struct Text<'a> {
    c: &'a Code,
    f: &'a Fun,
    out: String,
    indent: usize,
}

impl Text<'_> {
    fn line(&mut self, s: impl AsRef<str>) {
        let _ = writeln!(self.out, "{}{}", "  ".repeat(self.indent), s.as_ref());
    }

    fn name(&self, v: VarId) -> &str {
        &self.f.vars[v.index()].name
    }

    fn head(&mut self, id: FunId) {
        let f = self.f;
        let types = &self.c.types;
        let what = match f.kind {
            FunKind::User => format!("fn {}", f.name),
            FunKind::Action => format!("action a{} {:?}", id.0, f.name),
            FunKind::Guard => format!("guard g{} {:?}", id.0, f.name),
            FunKind::Token => format!("token k{} {:?}", id.0, f.name),
            FunKind::Clause { handler, .. } => format!("clause {}.{}", self.c.handlers[handler].name, f.name),
            FunKind::Init { .. } => format!("init {}", f.name),
            FunKind::Test => format!("test {}", f.name),
        };
        let params: Vec<String> = f
            .params
            .iter()
            .map(|p| {
                let mut s = format!("{}: {}", self.name(p.var), types.show(f.vars[p.var.index()].ty));
                match p.source {
                    ParamSource::Arg => {}
                    ParamSource::Rhs(j) => {
                        let _ = write!(s, " = rhs {}", j);
                    }
                    ParamSource::State => s.push_str(" = state"),
                }
                if p.walked {
                    s.push_str(" walked");
                } else if p.assigned {
                    s.push_str(" assigned");
                }
                s
            })
            .collect();
        let mut head = format!("{}({}) -> {}", what, params.join(", "), types.show(f.ret));
        let flags = self.flags();
        if !flags.is_empty() {
            let _ = write!(head, "   {}", flags.join(", "));
        }
        self.line(head);
    }

    fn flags(&self) -> Vec<String> {
        let f = &self.f.flags;
        let mut out = Vec::new();
        let mut when = |w: When, s: &str| match w {
            When::Never => {}
            When::Checked63 => out.push(format!("{} with 63-bit int", s)),
            When::Always => out.push(s.to_string()),
        };
        when(f.fails, "fails");
        when(f.uses_loc, "loc");
        let mut flag = |on: bool, s: String| if on { out.push(s) };
        flag(f.uses_rhs_locs, "rhs locs".into());
        flag(f.reports, "reports".into());
        flag(f.traces, "traces".into());
        let handlers = |hs: &[usize]| hs.iter().map(|h| self.c.handlers[*h].name.clone()).collect::<Vec<_>>().join(" ");
        flag(!f.reads.is_empty(), format!("reads {}", handlers(&f.reads)));
        flag(!f.writes.is_empty(), format!("writes {}", handlers(&f.writes)));
        let tys: Vec<String> = f.allocates.iter().map(|t| self.c.types.show(*t)).collect();
        flag(!tys.is_empty(), format!("allocates {}", tys.join(" ")));
        let xs: Vec<&str> = f.externs.iter().map(|x| self.c.externs[*x].name.as_str()).collect();
        flag(!xs.is_empty(), format!("externs {}", xs.join(" ")));
        flag(f.recursion == Recursion::Loop, "loop".into());
        flag(f.recursion == Recursion::Stack, if self.f.loops { "stack, loop".into() } else { "stack".into() });
        out
    }

    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            self.stmt(s);
        }
        self.end(&b.end);
    }

    fn nested(&mut self, b: &Block) {
        self.indent += 1;
        self.block(b);
        self.indent -= 1;
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { var, op } => self.line(format!("{} = {}", self.name(*var), self.op(op))),
            Stmt::Do(op) => self.line(format!("do {}", self.op(op))),
            Stmt::Unpack { pat, of } => self.line(format!("unpack {} = {}", self.pat(pat), self.atom(of))),
            Stmt::Join { vars, end } => {
                let names: Vec<&str> = vars.iter().map(|v| self.name(*v)).collect();
                self.line(format!("join {}", names.join(", ")).trim_end());
                self.indent += 1;
                self.end(end);
                self.indent -= 1;
            }
            Stmt::Report { level, diagnostic, detail } => {
                let d = diagnostic.as_ref().map_or(String::new(), |d| format!(" {}", self.atom(d)));
                self.line(format!("report {}{}", level.name(), d));
                self.nested(detail);
            }
            Stmt::SetState { handler, value } => self.line(format!("set_state {} {}", self.c.handlers[*handler].name, self.atom(value))),
        }
    }

    fn end(&mut self, e: &End) {
        match e {
            End::Yield(xs) => self.line(format!("yield {}", self.atoms(xs)).trim_end()),
            End::Again(xs) => {
                let xs: Vec<String> = xs.iter().map(|(i, a)| format!("{} = {}", self.name(self.f.params[*i].var), self.atom(a))).collect();
                self.line(format!("again {}", xs.join(", ")).trim_end());
            }
            End::Fail { message, at } => self.line(format!("fail {}{}", self.atom(message), self.at(at))),
            End::If { cond, then, else_ } => {
                self.line(format!("if {}", self.atom(cond)));
                self.nested(then);
                // A chain stays flat
                let mut rest = else_;
                while let ([], End::If { cond, then, else_ }) = (&rest.stmts[..], &rest.end) {
                    self.line(format!("else if {}", self.atom(cond)));
                    self.nested(then);
                    rest = else_;
                }
                self.line("else");
                self.nested(rest);
            }
            End::Match(m) => {
                self.line(format!("match {}", self.atoms(&m.on)).trim_end());
                for a in &m.arms {
                    // Without anything matched on, only the guards decide
                    let row = |ps: &Vec<Pat>| if ps.is_empty() { "_".into() } else { ps.iter().map(|p| self.pat(p)).collect::<Vec<_>>().join(", ") };
                    let alts: Vec<String> = a.alts.iter().map(row).collect();
                    self.line(format!("| {} =>", alts.join(" or ")));
                    self.indent += 1;
                    if let Some(g) = &a.guard {
                        self.line("when");
                        self.nested(g);
                        self.line("then");
                    }
                    self.block(&a.body);
                    self.indent -= 1;
                }
            }
        }
    }

    fn atoms(&self, xs: &[Atom]) -> String {
        xs.iter().map(|x| self.atom(x)).collect::<Vec<_>>().join(", ")
    }

    fn atom(&self, a: &Atom) -> String {
        match a {
            Atom::Var(v) => self.name(*v).to_string(),
            Atom::Here => "here".into(),
            Atom::RhsLoc(j) => format!("loc({})", j),
            Atom::Lit(l) => match l {
                Lit::Int(n) => n.to_string(),
                Lit::Float(f) => format!("{:?}", f),
                Lit::Bool(b) => b.to_string(),
                Lit::Str(s) => format!("{:?}", s),
                Lit::Unit => "()".into(),
                Lit::Enum { ty, ctor } => self.ctor(*ty, *ctor),
                Lit::None(_) => "None".into(),
                Lit::Nil(_) => "[]".into(),
                Lit::MapEmpty(_) => "map_empty".into(),
            },
        }
    }

    /// ` at l`, unless it is the usual one
    fn at(&self, a: &Atom) -> String {
        if *a == Atom::Here { String::new() } else { format!(" at {}", self.atom(a)) }
    }

    fn ctor(&self, ty: usize, ctor: usize) -> String {
        self.c.types.ctors(ty)[ctor].name.clone()
    }

    fn op(&self, op: &Op) -> String {
        let named = |f: &str, xs: &[Atom]| format!("{} {}", f, self.atoms(xs));
        match op {
            Op::Prim(p, xs) => named(&prim(p, &self.c.types), xs),
            Op::Arith(a, xs, at) => {
                let f = match a {
                    Arith::Add => "add",
                    Arith::Sub => "sub",
                    Arith::Mul => "mul",
                    Arith::Neg => "neg",
                };
                named(f, xs) + &self.at(at)
            }
            Op::Wide(n, at) => format!("wide {}{}", n, self.at(at)),
            Op::Checked(c, xs, at) => {
                let f = match c {
                    Checked::Div => "div",
                    Checked::Rem => "rem",
                    Checked::Shl => "shl",
                    Checked::Shr => "shr",
                    Checked::ParseInt => "parse_int",
                    Checked::ParseFloat => "parse_float",
                    Checked::ParseIntBase => "parse_int_base",
                    Checked::ParseHexFloat => "parse_hex_float",
                    Checked::Unescape => "unescape",
                };
                named(f, xs) + &self.at(at)
            }
            Op::Ctor { ty, ctor, args, loc } => {
                let args = if args.is_empty() { String::new() } else { format!("({})", self.atoms(args)) };
                let loc = loc.as_ref().map_or(String::new(), |l| format!(" loc {}", self.atom(l)));
                format!("{}{}{}", self.ctor(*ty, *ctor), args, loc)
            }
            Op::Record { ty, fields } => format!("{}({})", self.c.types.defs[*ty].name, self.atoms(fields)),
            Op::Field { of, ty, field } => format!("{}.{}", self.atom(of), self.c.types.fields(*ty)[*field].name.as_deref().unwrap_or("?")),
            Op::Tuple(xs) => format!("({})", self.atoms(xs)),
            Op::List(xs) => format!("[{}]", self.atoms(xs)),
            Op::Prepend(xs, rest) => format!("[{}, ..{}]", self.atoms(xs), self.atom(rest)),
            Op::Some(x) => format!("Some({})", self.atom(x)),
            Op::Concat(xs) => named("concat", xs),
            Op::Call { fun, args, at } => {
                let f = self.c.fun(*fun);
                let name = match f.kind {
                    FunKind::Clause { handler, .. } => format!("{}.{}", self.c.handlers[handler].name, f.name),
                    _ => f.name.clone(),
                };
                format!("call {}({}){}", name, self.atoms(args), self.at(at))
            }
            Op::Extern { ext, args, at } => format!("extern {}({}){}", self.c.externs[*ext].name, self.atoms(args), self.at(at)),
            Op::State(h) => format!("state {}", self.c.handlers[*h].name),
            Op::RangeLoc { lo, hi } => format!("range_loc {}..{}", lo, hi),
            Op::Trace(x, at) => format!("trace {}{}", self.atom(x), self.at(at)),
        }
    }

    fn pat(&self, p: &Pat) -> String {
        let many = |ps: &[Pat]| ps.iter().map(|p| self.pat(p)).collect::<Vec<_>>().join(", ");
        match p {
            Pat::Any => "_".into(),
            Pat::Bind(v, q) if **q == Pat::Any => self.name(*v).to_string(),
            Pat::Bind(v, q) => format!("{} @ {}", self.name(*v), self.pat(q)),
            Pat::Int(n) => n.to_string(),
            Pat::Str(s) => format!("{:?}", s),
            Pat::Bool(b) => b.to_string(),
            Pat::Enum { ty, ctor } => self.ctor(*ty, *ctor),
            Pat::Ctor { ty, ctor, args } if args.is_empty() => self.ctor(*ty, *ctor),
            Pat::Ctor { ty, ctor, args } if args.iter().all(|p| *p == Pat::Any) => format!("{}(..)", self.ctor(*ty, *ctor)),
            Pat::Ctor { ty, ctor, args } => format!("{}({})", self.ctor(*ty, *ctor), many(args)),
            Pat::Record { ty, fields } => {
                let named = self.c.types.fields(*ty).iter().zip(fields).filter(|(_, p)| **p != Pat::Any);
                let parts: Vec<String> = named.map(|(f, p)| format!("{}: {}", f.name.as_deref().unwrap_or("?"), self.pat(p))).collect();
                format!("{{{}}}", parts.join(", "))
            }
            Pat::Tuple(ps) => format!("({})", many(ps)),
            Pat::List { items, rest: None } => format!("[{}]", many(items)),
            Pat::List { items, rest: Some(r) } if **r == Pat::Any => format!("[{}, ..]", many(items)),
            Pat::List { items, rest: Some(r) } => format!("[{}, ..{}]", many(items), self.pat(r)),
            Pat::None => "None".into(),
            Pat::Some(p) => format!("Some({})", self.pat(p)),
        }
    }
}

fn prim(p: &Prim, types: &Types) -> String {
    let scalar = |s: &Scalar| match s {
        Scalar::Int => "int".to_string(),
        Scalar::Float => "float".into(),
        Scalar::Bool => "bool".into(),
        Scalar::Str => "string".into(),
        Scalar::Enum(d) => types.defs[*d].name.clone(),
    };
    match p {
        Prim::IntAnd => "and",
        Prim::IntOr => "or",
        Prim::IntXor => "xor",
        Prim::IntNot => "bit_not",
        Prim::IntLt => "lt",
        Prim::IntLe => "le",
        Prim::IntGt => "gt",
        Prim::IntGe => "ge",
        Prim::Eq(s) => return format!("eq<{}>", scalar(s)),
        Prim::Ne(s) => return format!("ne<{}>", scalar(s)),
        Prim::Not => "not",
        Prim::IntToStr => "int_to_string",
        Prim::Join => "join",
        Prim::Append => "append",
        Prim::Reverse => "reverse",
        Prim::Len => "len",
        Prim::Chars => "chars",
        Prim::CharCode => "char_code",
        Prim::CharOf => "char_of",
        Prim::IntToFloat => "int_to_float",
        Prim::FloatToStr => "float_to_string",
        Prim::StrLen => "str_len",
        Prim::StrContains => "contains",
        Prim::StartsWith => "starts_with",
        Prim::EndsWith => "ends_with",
        Prim::Slice => "slice",
        Prim::Replace => "replace",
        Prim::Trim => "trim",
        Prim::TrimStart => "trim_start",
        Prim::TrimEnd => "trim_end",
        Prim::ToLower => "to_lower",
        Prim::ToUpper => "to_upper",
        Prim::Split => "split",
        Prim::JoinWith => "join_with",
        Prim::Quote => "quote",
        Prim::LocOf => "loc_of",
        Prim::WithLoc => "with_loc",
        Prim::SameStart => "same_start",
        Prim::MapGet => "map_get",
        Prim::MapSet => "map_set",
        Prim::MapRemove => "map_remove",
    }
    .to_string()
}
