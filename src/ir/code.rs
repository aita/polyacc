//! The action IR: the bodies of functions, actions, guards and handler clauses in A-normal form.
//! Every operation takes atoms (variables and literals) and gives its value a name, so the order of
//! evaluation is the order of the statements, and nothing is left to decide by a backend: names
//! are resolved, `&&`, `||`, effects, handlers and record updates are expressed by simpler
//! things, self tail calls are jumps, and patterns are nested as in the source. `crate::lower`
//! builds it from the checked actions; `verify` checks its invariants; `text` prints it.
//!
//! It is part of the next version of the IR, which is being built beside the present one (`super::Ir`): the
//! interpreter runs it, the backends move to it one at a time (docs/DESIGN.md §5). Until they
//! have, it is not an interface for other crates.

/// Index into `Code::funs`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FunId(pub u32);

/// Index into `Fun::vars`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VarId(pub u32);

/// Index into `Types::all`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TyId(pub u32);

impl FunId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl VarId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

impl TyId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// All the code of a spec, and the declarations it refers to
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Code {
    pub types: Types,
    /// The `fn` declarations, in order, then the clauses and initial states of the handlers, the
    /// actions, the guards, the tokens and the tests. (A `fn` has the same number here as in the spec.)
    pub funs: Vec<Fun>,
    pub externs: Vec<Extern>,
    pub handlers: Vec<Handler>,
    /// The guards of the hidden terminals, by the number of the guard
    pub guards: Vec<FunId>,
    /// The values of the tokens that have an expression, by its number
    pub tokens: Vec<FunId>,
    /// What each production computes
    pub actions: Vec<ProdAction>,
    /// The `#[check]` function of each start rule
    pub checks: Vec<Option<FunId>>,
    /// The expected value of each `test` declaration. Only in code for the interpreter
    pub tests: Vec<Option<FunId>>,
}

// ---------------- Types ----------------

/// Every type in the spec once
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Types {
    /// The parts of a structural type come before it
    pub all: Vec<Type>,
    /// The declared types: the user's, `SyntaxError` and `Diagnostic`
    pub defs: Vec<TypeDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Type {
    /// 64-bit two's complement integer
    Int,
    Float,
    Bool,
    Str,
    Unit,
    Loc,
    /// Index into `Types::defs`
    Named(usize),
    List(TyId),
    Option(TyId),
    Tuple(Vec<TyId>),
    Map(TyId, TyId),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct TypeDef {
    pub name: String,
    pub kind: TypeDefKind,
    /// `SyntaxError` and `Diagnostic`
    pub builtin: bool,
    /// A variant type whose constructors all have no arguments (the built-ins never are)
    pub is_enum: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TypeDefKind {
    Variant(Vec<CtorDef>),
    Record(Vec<Field>),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct CtorDef {
    pub name: String,
    pub fields: Vec<Field>,
    /// Declared with named fields
    pub labeled: bool,
    /// The index of a named field `loc` of type `loc`: it is the constructor's location
    pub own_loc: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Field {
    /// None for a positional argument
    pub name: Option<String>,
    pub ty: TyId,
}

impl Types {
    pub fn get(&self, t: TyId) -> &Type {
        &self.all[t.index()]
    }

    /// The number of a type, which is added if it is new
    pub fn intern(&mut self, t: Type) -> TyId {
        let k = self.find(&t).unwrap_or_else(|| {
            self.all.push(t);
            self.all.len() - 1
        });
        TyId(k as u32)
    }

    /// The number of a checked type, which is added if it is new
    pub fn of(&mut self, t: &crate::elab::types::Ty) -> TyId {
        use crate::elab::types::Ty;
        let x = match t {
            Ty::Int => Type::Int,
            Ty::Float => Type::Float,
            Ty::Bool => Type::Bool,
            Ty::String => Type::Str,
            Ty::Loc => Type::Loc,
            // Type variables left after checking are unconstrained; any type does
            Ty::Unit | Ty::Var(_) | Ty::Error => Type::Unit,
            Ty::Named(id) => Type::Named(id.0 as usize),
            Ty::List(x) => Type::List(self.of(x)),
            Ty::Option(x) => Type::Option(self.of(x)),
            Ty::Tuple(xs) => Type::Tuple(xs.iter().map(|x| self.of(x)).collect()),
            Ty::Map(k, v) => Type::Map(self.of(k), self.of(v)),
        };
        self.intern(x)
    }

    fn find(&self, t: &Type) -> Option<usize> {
        self.all.iter().position(|x| x == t)
    }

    pub fn is_unit(&self, t: TyId) -> bool {
        *self.get(t) == Type::Unit
    }

    /// The definition of an enum type
    pub fn is_enum(&self, t: TyId) -> bool {
        matches!(self.get(t), Type::Named(d) if self.defs[*d].is_enum)
    }

    pub fn ctors(&self, def: usize) -> &[CtorDef] {
        match &self.defs[def].kind {
            TypeDefKind::Variant(cs) => cs,
            TypeDefKind::Record(_) => &[],
        }
    }

    /// The fields of a record type
    pub fn fields(&self, def: usize) -> &[Field] {
        match &self.defs[def].kind {
            TypeDefKind::Record(fs) => fs,
            TypeDefKind::Variant(_) => &[],
        }
    }

    /// The type as Pact writes it
    pub fn show(&self, t: TyId) -> String {
        match self.get(t) {
            Type::Int => "int".into(),
            Type::Float => "float".into(),
            Type::Bool => "bool".into(),
            Type::Str => "string".into(),
            Type::Unit => "()".into(),
            Type::Loc => "loc".into(),
            Type::Named(d) => self.defs[*d].name.clone(),
            Type::List(x) => format!("List<{}>", self.show(*x)),
            Type::Option(x) => format!("Option<{}>", self.show(*x)),
            Type::Tuple(xs) => format!("({})", xs.iter().map(|x| self.show(*x)).collect::<Vec<_>>().join(", ")),
            Type::Map(k, v) => format!("Map<{}, {}>", self.show(*k), self.show(*v)),
        }
    }
}

// ---------------- Declarations ----------------

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Extern {
    pub name: String,
    pub params: Vec<TyId>,
    pub ret: TyId,
}

/// A handler: a state of the parser, and what the operations of its effect do with it
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Handler {
    pub name: String,
    /// What the spec calls the state in the clauses
    pub state_name: String,
    pub state: TyId,
    /// The initial state (a `FunKind::Init`)
    pub init: FunId,
    /// By operation of the effect
    pub clauses: Vec<FunId>,
}

/// What a reduction computes from the values of the right-hand side
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProdAction {
    /// `S' -> S EOF`: accept (never reduced)
    Accept,
    /// The value of one symbol, as it is
    Pick(usize),
    /// An empty builder, for a list that grows at its end
    BuilderNil,
    /// A builder that holds the value of the one symbol
    BuilderOne,
    /// The builder at `list` with the value at `elem` added at the end
    BuilderPush { list: usize, elem: usize },
    /// The list of the builder at 0, in order
    Freeze,
    /// Run this function (a `FunKind::Action`)
    Run(FunId),
}

// ---------------- Functions ----------------

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Fun {
    pub kind: FunKind,
    /// The name in the spec; for an action the production as text
    pub name: String,
    pub params: Vec<Param>,
    /// The type of the value; a function of type `()` yields nothing
    pub ret: TyId,
    /// The variables, parameters included, in the order of their definitions
    pub vars: Vec<Var>,
    pub body: Block,
    /// The body is a loop: some block ends in `Again`
    pub loops: bool,
    pub flags: Flags,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FunKind {
    /// A `fn` declaration
    User,
    /// Run by `ProdAction::Run`. Productions with the same action share one
    Action,
    /// The condition of a guarded terminal, on the value of the token (`Rhs(0)`); it returns a bool
    Guard,
    /// The value of a token, from its text (`Rhs(0)`, a string)
    Token,
    /// Operation `op` of the effect of a handler. Its result is that of the operation, or the new
    /// state, or the pair of both
    Clause { handler: usize, op: usize, gives: Gives },
    /// The initial state of a handler
    Init { handler: usize },
    /// An expression of a `test` declaration or the command line; only in the interpreter
    Test,
}

/// What a clause returns
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Gives {
    /// The operation's result: the clause never changes the state
    Result,
    /// The new state: the operation's result is `()`
    State,
    /// The tuple of the result and the new state
    Both,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Param {
    pub var: VarId,
    pub source: ParamSource,
    /// Some `Again` changes it
    pub assigned: bool,
    /// It is a list that the function only walks: the body matches on it and passes its rest on, and
    /// has no other use of it. A target where the rest of a list is a copy keeps such a list
    /// and counts instead.
    pub walked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ParamSource {
    /// An argument
    Arg,
    /// The value of a right-hand-side symbol. Those that are not used have no parameter
    Rhs(usize),
    /// The current state of the handler, in a clause that uses it
    State,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Var {
    /// Unique in the function: the name in the spec, else `t`; with `_2`, `_3`, ... if that is taken
    pub name: String,
    pub ty: TyId,
    /// The spec names it
    pub from_source: bool,
}

/// What a function needs from its caller and does besides computing its value, itself or in the
/// functions it calls
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Flags {
    /// It can stop with an error
    pub fails: When,
    /// It can report diagnostics
    pub reports: bool,
    /// It prints values (`trace`). Only in code for the interpreter
    pub traces: bool,
    /// The handlers whose states it reads, and those whose states it changes
    pub reads: Vec<usize>,
    pub writes: Vec<usize>,
    /// The types of the values it makes, other than scalars and literals. Which of them need the
    /// arena depends on the target
    pub allocates: Vec<TyId>,
    /// It uses `Atom::Here`, other than to pass it to a function that does not
    pub uses_loc: When,
    /// It uses the locations of right-hand-side symbols
    pub uses_rhs_locs: bool,
    /// The externs it calls
    pub externs: Vec<usize>,
    pub recursion: Recursion,
}

/// `Checked63`: only where `int` has 63 bits and overflow is an error (OCaml's `int`)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum When {
    #[default]
    Never,
    Checked63,
    Always,
}

/// The integers of a target
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntModel {
    /// 64 bits, wrapping
    Wrap64,
    /// 63 bits; a result that does not fit is an error (`integer overflow`)
    Checked63,
}

impl When {
    pub fn holds(self, int: IntModel) -> bool {
        match self {
            When::Never => false,
            When::Checked63 => int == IntModel::Checked63,
            When::Always => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recursion {
    #[default]
    None,
    /// Only by `Again`
    Loop,
    /// It takes a stack frame of the host per level
    Stack,
}

// ---------------- Code ----------------

/// An operand. Reading one has no effect and cannot fail.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Atom {
    Var(VarId),
    Lit(Lit),
    /// `$loc` of the reduction, in a function the location it was called with
    Here,
    /// The location of a right-hand-side symbol
    RhsLoc(usize),
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Lit {
    /// It fits 63 bits (else it is `Op::Wide`)
    Int(i64),
    Float(f64),
    Bool(bool),
    Str(String),
    /// Every operand of type `()` is this
    Unit,
    Enum { ty: usize, ctor: usize },
    /// Of this option, list or map type
    None(TyId),
    Nil(TyId),
    /// Each use must make a new map, not take a shared constant: the versions of a map share its
    /// table, and using old ones is slow
    MapEmpty(TyId),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub end: End,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Stmt {
    Let { var: VarId, op: Op },
    /// An operation for its effect; its value, if it has one, is not used
    Do(Op),
    /// `let p = a`, where `p` cannot fail to match
    Unpack { pat: Pat, of: Atom },
    /// Run `end`, which branches; its `Yield`s give the variables their values and go on after
    /// this statement. (What comes before the branch comes before this statement.)
    Join { vars: Vec<VarId>, end: Box<End> },
    /// Decide the level (host overrides included); only if it is not `none`, run `detail`, which yields
    /// the message and the location, and record the report
    Report { level: Level, diagnostic: Option<Atom>, detail: Block },
    SetState { handler: usize, value: Atom },
}

pub use crate::elab::Level;

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum End {
    /// The values of the block: of the enclosing `Join`, `Report` or guard, or the function's result.
    /// Values of type `()` are left out
    Yield(Vec<Atom>),
    /// Assign these parameters (all the atoms are read first) and start the function again
    Again(Vec<(usize, Atom)>),
    /// Stop with an error
    Fail { message: Atom, at: Atom },
    If { cond: Atom, then: Box<Block>, else_: Box<Block> },
    Match(Match),
}

/// Take the first arm that has an alternative that matches and a guard that holds
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Match {
    /// Several: the parts of a tuple that no arm needs whole. None: only guards decide
    pub on: Vec<Atom>,
    /// In order, and exhaustive. The last one has no guard, so it needs no test
    pub arms: Vec<Arm>,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Arm {
    /// Alternatives (`p | q`), each with a pattern for each value of `on`. All bind the same
    /// variables. If the arm has a guard, no value matches two of them
    pub alts: Vec<Vec<Pat>>,
    /// It yields a bool; if that is false, go on with the next arm. Its end is a `Yield`, unless it
    /// never comes to its value
    pub guard: Option<Block>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Pat {
    /// It binds nothing and matches everything: also an unused variable, and `()`
    Any,
    /// `x`, and `x @ p`
    Bind(VarId, Box<Pat>),
    Int(i64),
    Str(String),
    Bool(bool),
    Enum { ty: usize, ctor: usize },
    Ctor { ty: usize, ctor: usize, args: Vec<Pat> },
    Record { ty: usize, fields: Vec<Pat> },
    Tuple(Vec<Pat>),
    /// `[p, q]`, or `[p, q, ..rest]`
    List { items: Vec<Pat>, rest: Option<Box<Pat>> },
    None,
    Some(Box<Pat>),
}

/// An operation: it reads its operands and gives a value
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Op {
    /// Total and pure
    Prim(Prim, Vec<Atom>),
    /// `+`, `-`, `*` and negation: they wrap, or fail at the location with `integer overflow` where
    /// `int` has 63 bits
    Arith(Arith, Vec<Atom>, Atom),
    /// An integer literal that does not fit 63 bits, with the location of the error where `int`
    /// has only those
    Wide(i64, Atom),
    /// An operation that can fail, with the location of its error
    Checked(Checked, Vec<Atom>, Atom),
    /// A constructor of a variant type that is not an enum. loc: the location of the value; None if
    /// the constructor has its own `loc` field
    Ctor { ty: usize, ctor: usize, args: Vec<Atom>, loc: Option<Atom> },
    Record { ty: usize, fields: Vec<Atom> },
    Field { of: Atom, ty: usize, field: usize },
    Tuple(Vec<Atom>),
    /// A list with these elements, at least one
    List(Vec<Atom>),
    /// `[a, b, ..xs]`
    Prepend(Vec<Atom>, Atom),
    Some(Atom),
    /// `a ++ "x" ++ b`: at least two strings
    Concat(Vec<Atom>),
    /// `at`: what is `Here` in the function
    Call { fun: FunId, args: Vec<Atom>, at: Atom },
    /// A host function. An error it raises is an error at `at`
    Extern { ext: usize, args: Vec<Atom>, at: Atom },
    /// The handler's current state
    State(usize),
    /// The location of the right-hand-side symbols `[lo, hi)`: `$loc` of an inlined rule. If there
    /// are none, it is the empty range at the end of the symbol before them, or at the start of
    /// `Here`
    RangeLoc { lo: usize, hi: usize },
    /// `trace(e)`: print the value, with the location. Only in code for the interpreter
    Trace(Atom, Atom),
}

/// The types that `==` compares
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Scalar {
    Int,
    Float,
    Bool,
    Str,
    Enum(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Prim {
    IntAnd,
    IntOr,
    IntXor,
    IntNot,
    IntLt,
    IntLe,
    IntGt,
    IntGe,
    Eq(Scalar),
    Ne(Scalar),
    Not,
    IntToStr,
    IntToFloat,
    /// As values are printed (docs/IR.md)
    FloatToStr,
    /// The concatenation of a list of strings (`concat`)
    Join,
    /// Of two lists
    Append,
    Reverse,
    Len,
    Chars,
    CharCode,
    CharOf,
    /// The operations on strings (docs/IR.md); positions count characters
    StrLen,
    StrContains,
    StartsWith,
    EndsWith,
    Slice,
    Replace,
    Trim,
    TrimStart,
    TrimEnd,
    ToLower,
    ToUpper,
    Split,
    /// Of a list of strings, with a separator
    JoinWith,
    /// Escapes `\u{1}` to `\u{4}`, which mean something in the source of a message (docs/IR.md)
    Quote,
    LocOf,
    /// `at(l, x)`
    WithLoc,
    SameStart,
    MapGet,
    MapSet,
    MapRemove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Arith {
    Add,
    Sub,
    Mul,
    Neg,
}

/// The errors are in docs/IR.md
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Checked {
    Div,
    Rem,
    Shl,
    Shr,
    ParseInt,
    ParseFloat,
    /// Of a string and the base
    ParseIntBase,
    ParseHexFloat,
    Unescape,
}

/// Whether an integer fits 63 bits
pub fn fits63(n: i64) -> bool {
    (-(1i64 << 62)..(1i64 << 62)).contains(&n)
}

// ---------------- Walks ----------------

impl Code {
    pub fn fun(&self, f: FunId) -> &Fun {
        &self.funs[f.index()]
    }

    /// The functions that are called with their arguments: the `fn` declarations, and those for the
    /// values of tokens, whose argument is the text. With each a name that no other has: a number for
    /// the latter
    pub fn functions(&self) -> impl Iterator<Item = (&Fun, String)> {
        (0..self.funs.len() as u32).map(FunId).filter(|f| self.fun(*f).is_function()).map(|f| (self.fun(f), self.fun_name(f)))
    }

    /// These, and the clauses and initial states of the handlers
    pub fn callable(&self) -> impl Iterator<Item = (FunId, &Fun)> {
        let is = |f: &Fun| f.is_function() || matches!(f.kind, FunKind::Clause { .. } | FunKind::Init { .. });
        (0..self.funs.len() as u32).map(|k| (FunId(k), self.fun(FunId(k)))).filter(move |(_, f)| is(f))
    }

    pub fn fun_name(&self, f: FunId) -> String {
        match self.fun(f).kind {
            FunKind::Token => f.0.to_string(),
            _ => self.fun(f).name.clone(),
        }
    }
}

impl Fun {
    pub fn is_function(&self) -> bool {
        matches!(self.kind, FunKind::User | FunKind::Token)
    }
}

impl Atom {
    pub fn var(&self) -> Option<VarId> {
        match self {
            Atom::Var(v) => Some(*v),
            _ => None,
        }
    }
}

impl Op {
    /// The operands, in the order of the source, locations included
    pub fn atoms(&self) -> Vec<&Atom> {
        match self {
            Op::Prim(_, xs) | Op::Record { fields: xs, .. } | Op::Tuple(xs) | Op::List(xs) | Op::Concat(xs) => xs.iter().collect(),
            Op::Arith(_, xs, at) | Op::Checked(_, xs, at) | Op::Prepend(xs, at) | Op::Call { args: xs, at, .. } | Op::Extern { args: xs, at, .. } => {
                xs.iter().chain([at]).collect()
            }
            Op::Ctor { args, loc, .. } => args.iter().chain(loc).collect(),
            Op::Field { of: x, .. } | Op::Some(x) | Op::Wide(_, x) => vec![x],
            Op::Trace(x, at) => vec![x, at],
            Op::State(_) | Op::RangeLoc { .. } => vec![],
        }
    }

    pub fn atoms_mut(&mut self) -> Vec<&mut Atom> {
        match self {
            Op::Prim(_, xs) | Op::Record { fields: xs, .. } | Op::Tuple(xs) | Op::List(xs) | Op::Concat(xs) => xs.iter_mut().collect(),
            Op::Arith(_, xs, at) | Op::Checked(_, xs, at) | Op::Prepend(xs, at) | Op::Call { args: xs, at, .. } | Op::Extern { args: xs, at, .. } => {
                xs.iter_mut().chain([at]).collect()
            }
            Op::Ctor { args, loc, .. } => args.iter_mut().chain(loc).collect(),
            Op::Field { of: x, .. } | Op::Some(x) | Op::Wide(_, x) => vec![x],
            Op::Trace(x, at) => vec![x, at],
            Op::State(_) | Op::RangeLoc { .. } => vec![],
        }
    }
}

impl Pat {
    /// The patterns directly inside
    pub fn parts(&self) -> Vec<&Pat> {
        match self {
            Pat::Bind(_, p) | Pat::Some(p) => vec![p],
            Pat::Ctor { args: ps, .. } | Pat::Record { fields: ps, .. } | Pat::Tuple(ps) => ps.iter().collect(),
            Pat::List { items, rest } => items.iter().chain(rest.as_deref()).collect(),
            Pat::Any | Pat::Int(_) | Pat::Str(_) | Pat::Bool(_) | Pat::Enum { .. } | Pat::None => vec![],
        }
    }

    pub fn parts_mut(&mut self) -> Vec<&mut Pat> {
        match self {
            Pat::Bind(_, p) | Pat::Some(p) => vec![p],
            Pat::Ctor { args: ps, .. } | Pat::Record { fields: ps, .. } | Pat::Tuple(ps) => ps.iter_mut().collect(),
            Pat::List { items, rest } => items.iter_mut().chain(rest.as_deref_mut()).collect(),
            Pat::Any | Pat::Int(_) | Pat::Str(_) | Pat::Bool(_) | Pat::Enum { .. } | Pat::None => vec![],
        }
    }

    /// The variables it binds, in order, added to `out`
    pub fn vars(&self, out: &mut Vec<VarId>) {
        if let Pat::Bind(v, _) = self {
            out.push(*v);
        }
        for p in self.parts() {
            p.vars(out);
        }
    }

    /// Whether every value of its type matches, without looking at the number of constructors
    pub fn irrefutable(&self) -> bool {
        match self {
            Pat::Any => true,
            Pat::Bind(..) | Pat::Record { .. } | Pat::Tuple(_) => self.parts().iter().all(|p| p.irrefutable()),
            Pat::List { items, rest: Some(r) } => items.is_empty() && r.irrefutable(),
            _ => false,
        }
    }
}

impl Stmt {
    /// The variables it defines, for the statements after it
    pub fn defines(&self) -> Vec<VarId> {
        match self {
            Stmt::Let { var, .. } => vec![*var],
            Stmt::Unpack { pat, .. } => {
                let mut out = vec![];
                pat.vars(&mut out);
                out
            }
            Stmt::Join { vars, .. } => vars.clone(),
            Stmt::Do(_) | Stmt::Report { .. } | Stmt::SetState { .. } => vec![],
        }
    }

    /// Its own operation and operands (not those of the blocks inside)
    pub fn op(&self) -> Option<&Op> {
        match self {
            Stmt::Let { op, .. } | Stmt::Do(op) => Some(op),
            _ => None,
        }
    }
}

impl Code {
    /// Whether it uses the functions on strings, which are in a part of the runtime of their own
    pub fn uses_strings(&self) -> bool {
        struct Uses(bool);
        impl Visit for Uses {
            fn stmt(&mut self, s: &Stmt) {
                self.0 |= match s.op() {
                    Some(Op::Prim(p, _)) => {
                        use Prim::*;
                        matches!(p, FloatToStr | StrLen | StrContains | StartsWith | EndsWith | Slice | Replace | Trim | TrimStart | TrimEnd | ToLower | ToUpper | Split | JoinWith)
                    }
                    Some(Op::Checked(c, ..)) => matches!(c, Checked::ParseIntBase | Checked::ParseHexFloat | Checked::Unescape),
                    _ => false,
                };
            }
        }
        let mut uses = Uses(false);
        self.funs.iter().for_each(|f| f.body.visit(&mut uses));
        uses.0
    }
}

/// Called on each part of some code, outer parts first, in the order of the source
pub trait Visit {
    fn stmt(&mut self, _s: &Stmt) {}
    fn end(&mut self, _e: &End) {}
    fn atom(&mut self, _a: &Atom) {}
}

impl Block {
    pub fn visit(&self, v: &mut impl Visit) {
        for s in &self.stmts {
            v.stmt(s);
            match s {
                Stmt::Let { op, .. } | Stmt::Do(op) => op.atoms().into_iter().for_each(|a| v.atom(a)),
                Stmt::Unpack { of, .. } => v.atom(of),
                Stmt::Join { end, .. } => end.visit(v),
                Stmt::Report { diagnostic, detail, .. } => {
                    diagnostic.iter().for_each(|a| v.atom(a));
                    detail.visit(v);
                }
                Stmt::SetState { value, .. } => v.atom(value),
            }
        }
        self.end.visit(v);
    }
}

impl End {
    pub fn visit(&self, v: &mut impl Visit) {
        v.end(self);
        match self {
            End::Yield(xs) => xs.iter().for_each(|a| v.atom(a)),
            End::Again(xs) => xs.iter().for_each(|(_, a)| v.atom(a)),
            End::Fail { message, at } => {
                v.atom(message);
                v.atom(at);
            }
            End::If { cond, then, else_ } => {
                v.atom(cond);
                then.visit(v);
                else_.visit(v);
            }
            End::Match(m) => {
                m.on.iter().for_each(|a| v.atom(a));
                for arm in &m.arms {
                    arm.guard.iter().for_each(|g| g.visit(v));
                    arm.body.visit(v);
                }
            }
        }
    }

    /// The blocks directly inside, guards of arms excluded
    pub fn branches(&self) -> Vec<&Block> {
        match self {
            End::If { then, else_, .. } => vec![then, else_],
            End::Match(m) => m.arms.iter().map(|a| &a.body).collect(),
            End::Yield(_) | End::Again(_) | End::Fail { .. } => vec![],
        }
    }

    pub fn branches_mut(&mut self) -> Vec<&mut Block> {
        match self {
            End::If { then, else_, .. } => vec![then, else_],
            End::Match(m) => m.arms.iter_mut().map(|a| &mut a.body).collect(),
            End::Yield(_) | End::Again(_) | End::Fail { .. } => vec![],
        }
    }

    /// Whether some path through it ends in a `Yield`
    pub fn yields(&self) -> bool {
        matches!(self, End::Yield(_)) || self.branches().iter().any(|b| b.end.yields())
    }
}
