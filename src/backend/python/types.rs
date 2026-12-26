//! Types in Python: annotations, the classes of the grammar, the descriptions with which the runtime
//! prints values, and the setters that make them.

use super::plain::Plain;
use super::{py_float, py_str, tuple_body, Emitter, KEYWORDS, RESERVED};
use crate::emit::Program;
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};

/// What the parts of the backend read
pub struct Cx<'a> {
    pub p: &'a Program<'a>,
    /// Names that a local variable cannot have
    pub taken: HashSet<String>,
    /// Whether the depth of the recursion of a function depends on its arguments, also through other
    /// functions
    pub deep: Vec<bool>,
    /// Whether there are options that `wraps` is true for
    pub has_some: bool,
    /// By type, whether a value can hold an object that an extern made, or a map. Such objects belong to
    /// the user, who may have made them part of a reference cycle, so the garbage collector must go on
    /// tracking them and all that refers to them. Results of plain types (`int`, `string`, enums, ...) do
    /// not count: they are not containers, and the compiled parsing loop checks that when it runs. Maps
    /// count since they share a mutable dict
    pub open: Vec<bool>,
    /// The constructors, and the records (constructor 0), that actions and functions make
    pub made: RefCell<BTreeSet<(usize, usize)>>,
    /// For a plain module
    pub plain: Option<Plain>,
    /// The types that the host has already
    pub hosts: crate::backend::host::Hosts,
}

impl<'a> Cx<'a> {
    pub fn new(p: &'a Program<'a>) -> Cx<'a> {
        let n = &p.names;
        let mut taken: HashSet<String> = RESERVED.iter().chain(KEYWORDS).map(|s| s.to_string()).collect();
        taken.extend(["__v", "__l", "__loc", "__x", "__r", "_ast", "_to_host", "_of_host", "_HOST_NAMES", "_States", "_t", "_abc", "_re", "_dc", "_enum"].map(String::from));
        // The names that the runtime defines, which actions and functions use (`_int_of_string`, ...)
        taken.extend(super::runtime_globals());
        for (d, t) in p.code.types.defs.iter().zip(&n.types) {
            taken.insert(t.name.clone());
            if !d.is_enum {
                taken.extend(t.ctors.iter().map(|c| c.name.clone()));
            }
            taken.extend(t.ctors.iter().chain([&t.record]).flat_map(|c| c.parts.values().cloned()));
        }
        taken.extend(n.funs.iter().chain([&n.features, &n.levels]).chain(n.feature.iter().map(|f| &f.ty)).cloned());
        Cx { p, taken, deep: deep(&p.code), has_some: has_some(p), open: open(p), made: Default::default(), plain: None, hosts: Default::default() }
    }

    /// The name of a function: a `fn` of the spec, or a clause or the initial state of a handler
    pub fn fun(&self, f: FunId) -> String {
        let g = self.p.code.fun(f);
        match g.kind {
            FunKind::Clause { .. } => format!("_op_{}", g.name),
            FunKind::Init { .. } => format!("_init_{}", g.name),
            _ => self.p.names.funs[f.index()].clone(),
        }
    }

    pub fn types(&self) -> &'a Types {
        &self.p.code.types
    }

    pub fn is_syntax_error(&self, def: usize) -> bool {
        def == self.p.c.syntax_error_type.0 as usize
    }

    /// Whether this function of a plain module makes the list of a comprehension: it appends the elements to its
    /// last argument, which has them in the order of the comprehension, and not backwards as in the IR
    pub fn pushes(&self, f: FunId) -> bool {
        self.plain.is_some() && self.p.c.funs.get(f.index()).is_some_and(|i| i.collects)
    }

    /// Whether an option of this type is `Some(x)` or `None`, since `None` can also be what is in it.
    /// All others are `x` or `None`
    pub fn wraps(&self, option: TyId) -> bool {
        matches!(self.types().get(option), Type::Option(x) if matches!(self.types().get(*x), Type::Option(_)))
    }

    /// The type of what is in an option
    pub fn elem(&self, option: TyId) -> TyId {
        match self.types().get(option) {
            Type::Option(x) => *x,
            t => unreachable!("{:?} is no option", t),
        }
    }

    /// The annotation of a type
    pub fn ann(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "str".into(),
            Type::Loc => "Loc".into(),
            Type::Unit => "tuple[()]".into(),
            Type::Named(d) => self.p.names.types[*d].name.clone(),
            Type::List(x) => format!("{}[{}]", if self.plain.is_some() { "list" } else { "FrozenList" }, self.ann(*x)),
            // (Each has a class of its own, see plain.rs)
            Type::Map(..) if self.plain.is_some() => format!("M{}", &self.plain.as_ref().unwrap().id(t)[1..]),
            Type::Map(k, v) => format!("Map[{}, {}]", self.ann(*k), self.ann(*v)),
            Type::Option(x) if self.wraps(t) => format!("Some[{}] | None", self.ann(*x)),
            Type::Option(x) => format!("{} | None", self.ann(*x)),
            Type::Tuple(ts) => format!("tuple[{}]", ts.iter().map(|t| self.ann(*t)).collect::<Vec<_>>().join(", ")),
        }
    }

    /// The same in a class with these members, which hide the built-in types there
    pub fn ann_beside(&self, t: TyId, members: &[String]) -> String {
        beside(&self.ann(t), members)
    }

    /// A member of an enum
    pub fn member(&self, def: usize, ctor: usize) -> String {
        let t = &self.p.names.types[def];
        format!("{}.{}", t.name, t.ctors[ctor].name)
    }

    /// A literal of the host over `ns`, the globals of the module
    pub fn host_literal(&self, l: &Lit) -> Option<String> {
        Some(match l {
            Lit::Int(n) => n.to_string(),
            Lit::Float(f) => py_float(*f),
            Lit::Bool(b) => if *b { "True" } else { "False" }.into(),
            Lit::Str(s) => py_str(s),
            Lit::Unit => "()".into(),
            Lit::Enum { ty, ctor } => {
                let t = &self.p.names.types[*ty];
                format!("ns[{}].{}", py_str(&t.name), t.ctors[*ctor].name)
            }
            Lit::None(_) => "None".into(),
            Lit::Nil(_) | Lit::MapEmpty(_) => return None,
        })
    }

    /// The class of a constructor, or of a record, and its slots; the automatic location is the last
    pub fn class(&self, (def, ctor): (usize, usize)) -> (&'a str, Vec<String>) {
        let t = &self.p.names.types[def];
        let (name, c) = match t.ctors.get(ctor) {
            Some(c) => (&c.name, c),
            None => (&t.name, &t.record),
        };
        (name, c.fields.iter().chain(&c.auto_loc).cloned().collect())
    }

    /// The description of a type for `_sexp`
    fn desc(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => "\"i\"".into(),
            Type::Float => "\"f\"".into(),
            Type::Bool => "\"b\"".into(),
            Type::Str => "\"s\"".into(),
            Type::Unit => "\"u\"".into(),
            Type::Loc => "\"l\"".into(),
            Type::Named(_) => "\"N\"".into(),
            Type::List(x) => format!("(\"L\", {})", self.desc(*x)),
            Type::Map(k, v) => format!("(\"M\", {}, {})", self.desc(*k), self.desc(*v)),
            Type::Option(x) => format!("(\"{}\", {})", if self.wraps(t) { "S" } else { "O" }, self.desc(*x)),
            Type::Tuple(ts) => format!("(\"T\", ({},))", ts.iter().map(|t| self.desc(*t)).collect::<Vec<_>>().join(", ")),
        }
    }
}

/// Whether there is a type with an option in an option (also of a function that is never called: it is
/// printed too)
pub fn has_some(p: &Program) -> bool {
    p.facts.iter().any(|f| f.nested_option)
}

fn open(p: &Program) -> Vec<bool> {
    let types = &p.code.types;
    let mut out: Vec<bool> = types.all.iter().zip(&p.facts).map(|(t, f)| f.from_extern || matches!(t, Type::Map(..))).collect();
    // The user can make the first states of the handlers
    p.code.handlers.iter().filter(|h| !p.facts[h.state.index()].scalar).for_each(|h| out[h.state.index()] = true);
    loop {
        let any = |ts: &[TyId]| ts.iter().any(|t| out[t.index()]);
        let part = |t: &Type| match t {
            Type::List(x) | Type::Option(x) => any(&[*x]),
            Type::Tuple(ts) => any(ts),
            Type::Named(d) => match &types.defs[*d].kind {
                TypeDefKind::Variant(cs) => cs.iter().any(|c| c.fields.iter().any(|f| any(&[f.ty]))),
                TypeDefKind::Record(fs) => fs.iter().any(|f| any(&[f.ty])),
            },
            _ => false,
        };
        let next: Vec<bool> = types.all.iter().zip(&out).map(|(t, o)| *o || part(t)).collect();
        if next == out {
            return out;
        }
        out = next;
    }
}

/// The functions that recurse, and those that call them
fn deep(code: &Code) -> Vec<bool> {
    struct Calls<'a>(&'a [bool], bool);
    impl Visit for Calls<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let Some(Op::Call { fun, .. }) = s.op() {
                self.1 |= self.0[fun.index()];
            }
        }
    }
    let mut out: Vec<bool> = code.funs.iter().map(|f| f.flags.recursion == Recursion::Stack).collect();
    loop {
        let next: Vec<bool> = code
            .funs
            .iter()
            .zip(&out)
            .map(|(f, deep)| {
                let mut calls = Calls(&out, *deep);
                f.body.visit(&mut calls);
                calls.1
            })
            .collect();
        if next == out {
            return out;
        }
        out = next;
    }
}

/// The built-in types of annotations
pub const BUILTINS: &[&str] = &["int", "float", "bool", "str", "tuple"];

/// `ann` where these names stand for something else than the built-in types
pub fn beside(ann: &str, members: &[String]) -> String {
    let mut out = ann.to_string();
    for &t in BUILTINS.iter().chain(&["list"]) {
        if members.iter().any(|m| m == t) {
            let words = out.split_inclusive(|c: char| !(c.is_alphanumeric() || c == '_'));
            out = words.map(|w| if w.trim_end_matches(|c: char| !(c.is_alphanumeric() || c == '_')) == t { format!("_builtins.{}", w) } else { w.to_string() }).collect();
        }
    }
    out
}

impl Emitter<'_> {
    pub(super) fn types(&mut self) {
        let x = self.x;
        let dataclass = if x.plain.is_some() { "@_dc.dataclass" } else { "@_dc.dataclass(frozen=True, slots=True)" };
        for (i, d) in x.types().defs.iter().enumerate() {
            let names = &x.p.names.types[i];
            let cls = &names.name;
            match &d.kind {
                // Defined by the runtime (shared with ParseError.errors)
                _ if x.is_syntax_error(i) || x.hosts.get(i).is_some() => {}
                TypeDefKind::Variant(cs) if d.is_enum => {
                    self.line(format!("class {}(_enum.Enum):", cls));
                    for (c, n) in cs.iter().zip(&names.ctors) {
                        self.line(format!("    {} = {}", n.name, py_str(&c.name)));
                    }
                    self.line("");
                    self.line("");
                }
                TypeDefKind::Variant(cs) => {
                    self.line(format!("class {}:", cls));
                    self.line(format!("    \"\"\"Common base class for the constructors of `{}`.\"\"\"", d.name));
                    self.line("");
                    if x.plain.is_none() {
                        self.line("    __slots__ = ()");
                    }
                    // If every constructor has `loc: Loc`, expose it on the base class type as well
                    if names.ctors.iter().all(|c| c.auto_loc.as_deref().is_none_or(|l| l == "loc")) {
                        self.line("    loc: Loc");
                    }
                    self.line("");
                    self.line("");
                    for (c, n) in cs.iter().zip(&names.ctors) {
                        self.line(dataclass);
                        self.line(format!("class {}({}):", n.name, cls));
                        for (f, fd) in n.fields.iter().zip(&c.fields) {
                            self.line(format!("    {}: {}", f, x.ann_beside(fd.ty, &n.fields)));
                        }
                        if let (Some(lf), Some(_)) = (&n.auto_loc, &x.plain) {
                            self.line(format!("    {}: Loc = _dc.field(compare=False, repr=False)", lf));
                        } else if let Some(lf) = &n.auto_loc {
                            self.line(format!("    {}: Loc = _dc.field(default=NO_LOC, compare=False, repr=False, kw_only=True)", lf));
                        } else if n.fields.is_empty() {
                            self.line("    pass");
                        }
                        self.line("");
                        self.line("");
                    }
                    if x.plain.is_some() {
                        continue;
                    }
                    let ctors: Vec<&str> = names.ctors.iter().map(|c| c.name.as_str()).collect();
                    self.line(format!("_ctors({})", ctors.join(", ")));
                    self.line("");
                    self.line("");
                }
                TypeDefKind::Record(fs) => {
                    self.line(dataclass);
                    self.line(format!("class {}:", cls));
                    for (f, fd) in names.record.fields.iter().zip(fs) {
                        self.line(format!("    {}: {}", f, x.ann_beside(fd.ty, &names.record.fields)));
                    }
                    if fs.is_empty() {
                        self.line("    pass");
                    }
                    self.line("");
                    self.line("");
                }
            }
        }
    }

    /// The setters of the slots of the user types that actions build (`_mk_<class>_<field number>`): an
    /// action builds a value with `object.__new__` and the setters, which is about twice as fast as
    /// calling a frozen dataclass.
    pub(super) fn makers(&mut self) {
        let x = self.x;
        let made = x.made.borrow();
        for &(def, k) in made.iter() {
            let (cls, fields) = x.class((def, k));
            let t = &x.p.names.types[def];
            let mk = &t.ctors.get(k).unwrap_or(&t.record).parts["mk"];
            for (i, f) in fields.iter().enumerate() {
                self.line(format!("{}_{} = _setter({}, {})", mk, i, cls, py_str(f)));
            }
        }
        if !made.is_empty() {
            self.line("");
            self.line("");
        }
    }

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        self.line("_SEXP_INFO: dict[type, _SexpInfo] = {");
        for (i, d) in x.types().defs.iter().enumerate() {
            let names = &x.p.names.types[i];
            let host = x.hosts.get(i).is_some();
            let mut class = |cls: &str, name: &str, kind: &str, slots: &[String], fields: &[Field]| {
                let part = |(f, fd): (&String, &Field)| format!("({}, {}, {})", py_str(f), py_str(fd.name.as_deref().unwrap_or("")), if host && *x.types().get(fd.ty) == Type::Loc { "\"h\"".into() } else { x.desc(fd.ty) });
                let parts: Vec<String> = slots.iter().zip(fields).map(part).collect();
                self.line(format!("    {}: ({}, \"{}\", ({})),", cls, py_str(name), kind, tuple_body(&parts)));
            };
            match &d.kind {
                TypeDefKind::Variant(_) if d.is_enum => {}
                TypeDefKind::Variant(cs) => cs.iter().zip(&names.ctors).for_each(|(c, n)| class(&n.name, &c.name, "c", &n.fields, &c.fields)),
                TypeDefKind::Record(fs) => class(&names.name, &d.name, "r", &names.record.fields, fs),
            }
        }
        if x.has_some {
            self.line("    Some: (\"Some\", \"c\", ((\"value\", \"\", \"?\"),)),");
        }
        self.line("}");
        self.line("");
        self.line("");
        self.line("def to_sexp(value: object) -> str:");
        self.line("    \"\"\"Convert a value to a canonical S-expression (automatic location fields are omitted).");
        self.line("");
        self.line("    A top-level option is inferred from the runtime value, so `Just x` is shown as `x`.");
        self.line("    \"\"\"");
        if x.has_some {
            // The options in `Some` are options at the top too, which it shows for their type but not here
            self.line("    inner = value");
            self.line("    while type(inner) is Some:");
            self.line("        inner = inner.value");
            self.line("        if inner is None:");
            self.line("            value = _t.cast(\"Some[object]\", value).value");
        }
        self.line("    return _sexp(value, \"?\", _SEXP_INFO)");
        self.line("");
        self.line("");
    }
}
