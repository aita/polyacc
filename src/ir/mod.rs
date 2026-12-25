//! The backend IR: everything a code generator needs to write a parser for a spec, as plain data.
//!
//! `build` computes it from the checked spec (`Checked`), the expanded grammar (`Grammar`) and the
//! tables of every configuration (`Variants`), with the same shared computations the built-in
//! backends use (`backend::error_info`, `glr_extra`, `repair_tables`, ...), so a
//! backend that reads only `Ir` produces parsers that behave exactly like the built-in ones.
//!
//! The types here are the interface of backends added with `polypact::plugin`; they are versioned
//! with the crate (semver) and `IR_VERSION`. `polypact ir` writes an `Ir` as an S-expression or as
//! JSON (`tree`), for debugging and tools; those dumps are not a stable interface.
//!
//! Numbering, used throughout:
//! - terminals: 0 is the end of input, 1 is `error` (and the lexer's error token), then the
//!   tokens in declaration order (`Terminal::token`), then the hidden terminals of guarded
//!   occurrences (`Terminal::guard`);
//! - nonterminals and productions: as in the grammar; production numbers are the same in every
//!   configuration, a configuration's table just leaves some out;
//! - types: `TypeId`s are indexes into `Ir::types`; constructors and fields are numbered in
//!   declaration order.
//!
//! See docs/IR.md for the runtime semantics a backend implements on top of these tables.

pub mod code;
pub mod facts;
pub mod nesting;
pub mod text;
pub mod tree;
pub mod verify;

use crate::elab::texpr::{Callee as TCallee, TArm, TExpr, TExprKind, TPat, VarRef};
use crate::elab::types::{Builtin, Payload, Ty, TypeKind};
use crate::elab::{Checked, LexTarget};
use crate::grammar::{GSym, Grammar, NontermKind, Variants};

pub use nesting::Nesting;

/// Version of the IR's shape; it changes when a field or variant is added, removed or changes meaning.
pub const IR_VERSION: u32 = 13;

/// A spec, ready for code generation.
#[derive(Clone, Debug)]
pub struct Ir {
    /// `IR_VERSION`
    pub version: u32,
    /// The grammar's name (`grammar Calc`)
    pub name: String,
    /// The module name the built-in backends use: the name in snake_case (`calc`)
    pub module: String,
    /// `#[glr]`: the parsers are GLR parsers (see `Table::glr_extra`)
    pub glr: bool,
    /// `#[repair]`: repairs are tried before the error symbol, and there is a value after them.
    /// Otherwise they come last, and only find more errors (see `Ir::repair_tables`)
    pub repair: bool,
    /// Every type: user declarations and the built-in `SyntaxError` and `Diagnostic`
    pub types: Vec<TypeDef>,
    /// The record type of syntax errors (the value of the `error` symbol)
    pub syntax_error_type: TypeId,
    /// The variant type whose constructors are the `diagnostic` declarations, if there are some
    pub diagnostic_type: Option<TypeId>,
    /// `diagnostic` declarations, in order
    pub diagnostics: Vec<DiagnosticDef>,
    pub terminals: Vec<Terminal>,
    pub nonterminals: Vec<Nonterminal>,
    pub productions: Vec<Production>,
    /// The rules of the spec, with the actions of their alternatives
    pub rules: Vec<Rule>,
    /// Start rules, in declaration order
    pub starts: Vec<Start>,
    /// `feature` declarations, in order
    pub features: Vec<Feature>,
    /// Multiplier of each feature's value in a configuration number
    pub strides: Vec<usize>,
    /// Every configuration, by number
    pub configs: Vec<Config>,
    /// Some token or skip has `#[when]`: the lexer depends on the configuration
    pub lexer_varies: bool,
    /// The lexers; empty if no token has a pattern (tokens come from an external lexer)
    pub lexers: Vec<Lexer>,
    /// The lexical contexts, `main` first
    pub contexts: Vec<Context>,
    /// The skips with names
    pub kept: Vec<KeptSkip>,
    /// The parse tables; configurations with the same productions share one
    pub tables: Vec<Table>,
    /// What repairs and recovery need
    pub repair_tables: RepairTables,
    pub externs: Vec<Extern>,
    /// `fn` declarations
    pub functions: Vec<Function>,
    /// `effect` declarations. (This and the next two were added in IR version 3.)
    pub effects: Vec<Effect>,
    /// `handler` declarations: the states of a parser, in this order
    pub handlers: Vec<Handler>,
    /// The distinct guarded occurrences of tokens, `IDENT if e`, in the order of the spec
    pub guards: Vec<Guard>,
    /// `locale` declarations. If there are some, the messages of `Fail` and of reports are sources
    /// (docs/IR.md, "Locales"). (Added in IR version 9)
    pub locales: Vec<Locale>,
    /// What tells that an input is of another configuration, if there are different ones and the parsers can
    /// try them (docs/IR.md, "Other dialects"). (Added in IR version 12)
    pub dialects: Option<Dialects>,
}

/// Conditions are indexes into `conditions`, of which the first one always holds
#[derive(Clone, Debug)]
pub struct Dialects {
    pub conditions: Vec<Condition>,
    /// Of each production: its own condition, and where it is in the grammar with those of its symbols
    pub productions: Vec<(usize, usize)>,
    /// The condition of each terminal
    pub terminals: Vec<usize>,
    /// The condition of each pattern of each lexer that is a skip (0 for tokens)
    pub skips: Vec<Vec<usize>>,
    /// For each configuration, those to try, in this order
    pub tries: Vec<Vec<usize>>,
}

#[derive(Clone, Debug)]
pub struct Condition {
    /// What needs it, as messages call it ("": there is no name)
    pub what: String,
    /// The condition as the spec writes it ("": that of something else tells more)
    pub text: String,
    /// The configurations where it holds
    pub holds: Vec<bool>,
}

/// The messages in another language
#[derive(Clone, Debug)]
pub struct Locale {
    pub name: String,
    /// The English messages and their translations, sorted by the first
    pub messages: Vec<(String, String)>,
}

impl Ir {
    /// Whether the spec has effects or guarded terminals, which a backend must support to
    /// generate a correct parser (`plugin::Backend::supports_effects`)
    pub fn has_effects(&self) -> bool {
        !self.effects.is_empty() || !self.guards.is_empty()
    }
}

/// An index into `Ir::types`
pub type TypeId = usize;

/// A type of a value.
#[derive(Clone, Debug, PartialEq)]
pub enum Type {
    /// 64-bit two's complement integer
    Int,
    /// IEEE 754 double
    Float,
    Bool,
    /// Unicode text
    String,
    /// A source range (`Loc`)
    Loc,
    Unit,
    Named(TypeId),
    List(Box<Type>),
    Option(Box<Type>),
    Tuple(Vec<Type>),
    /// `Map<K, V>`, a persistent map (DESIGN §3.5): keys are int, string, bool or enum values
    Map(Box<Type>, Box<Type>),
}

#[derive(Clone, Debug)]
pub struct TypeDef {
    pub name: String,
    pub kind: TypeDefKind,
    /// `SyntaxError` and `Diagnostic`
    pub builtin: bool,
    /// A variant type whose constructors all have no arguments (the built-ins never are)
    pub is_enum: bool,
}

#[derive(Clone, Debug)]
pub enum TypeDefKind {
    /// A variant type. Its values carry the location of the action that built them (`loc_of`).
    Variant(Vec<CtorDef>),
    /// A record type (`type P = { x: Int }`); its constructor has the type's name
    Record(Vec<Field>),
}

#[derive(Clone, Debug)]
pub struct CtorDef {
    pub name: String,
    /// Arguments in order; named if the constructor was declared with fields (`C { a: Int }`)
    pub fields: Vec<Field>,
    pub labeled: bool,
    /// The index of a named field `loc` of type `Loc`, if there is one: it is the constructor's
    /// location (`loc_of` returns it, `at` replaces it), instead of the location of the action
    /// that builds the value. (Added in IR version 2.)
    pub own_loc: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Field {
    /// None for a positional argument
    pub name: Option<String>,
    pub ty: Type,
}

/// `diagnostic(CODE) Name(T, ...)`
#[derive(Clone, Debug)]
pub struct DiagnosticDef {
    /// The constructor's name (`DuplicateCase`)
    pub name: String,
    /// The name hosts and the command line use (`duplicate-case`)
    pub kebab: String,
    pub code: Option<String>,
    /// The constructor's index in the `Diagnostic` type
    pub ctor: usize,
}

#[derive(Clone, Debug)]
pub struct Terminal {
    /// How the runtimes name the terminal in messages: `"+"` for a literal token (quoted), `NUM`
    /// for a named one, `error`; terminal 0 is named `end of input` (its grammar name is `EOF`)
    pub name: String,
    /// An identifier for generated code (`EOF`, `ERROR`, `PLUS`, `NUM`), unique among terminals
    pub ident: String,
    /// Value type (`Unit` for tokens without a value; `SyntaxError` for `error`)
    pub ty: Type,
    pub has_value: bool,
    /// The token's index in declaration order (None for end of input, error and hidden terminals)
    pub token: Option<usize>,
    /// The token's name, if declared with one (`token NUM`)
    pub token_name: Option<String>,
    /// The literal text, for a literal token
    pub literal: Option<String>,
    /// How the lexer computes the value from the text (None: no value)
    pub convert: Option<Convert>,
    /// The token has no pattern: an external lexer must supply it
    pub external: bool,
    /// A hidden terminal, which no lexer produces: the parser reads the token `Guard::token` as this
    /// terminal when the guard (an index into `Ir::guards`) holds. Its name is for messages.
    /// (Added in IR version 3.)
    pub guard: Option<usize>,
}

/// The conversion of a token's text into its value
#[derive(Clone, Debug)]
pub enum Convert {
    /// The text itself (a `String`)
    Identity,
    /// A built-in function on the text, by name (`parse_int`, `parse_float`)
    Builtin(String),
    /// An extern function on the text
    Extern(usize),
    /// An expression, with the text as its slot 0
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Nonterminal {
    /// The grammar symbol's name (`expr`, `list(item)`, `program'`)
    pub name: String,
    /// How GLR ambiguity reports name it (`backend::nonterm_names`)
    pub display: String,
    pub ty: Type,
    pub kind: NonterminalKind,
}

/// What a nonterminal stands for
#[derive(Clone, Debug)]
pub enum NonterminalKind {
    /// A user rule
    Rule(usize),
    /// The expansion of `option(X)`, `list(X)`, ... (the macro's name)
    Macro(String),
    /// A list under construction (a reversed linked list) inside a `list(...)` expansion
    Builder,
    /// The augmented start symbol `S' -> S EOF` of start rule `.0`
    Start(usize),
}

/// A grammar symbol
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Symbol {
    T(usize),
    N(usize),
}

#[derive(Clone, Debug)]
pub struct Production {
    pub lhs: usize,
    pub rhs: Vec<Symbol>,
    pub action: ProdAction,
    /// `#[prefer]` (GLR ambiguity resolution)
    pub prefer: bool,
    /// What to do with the depths of the values, for the limit of nesting. None: this value's need not be known
    pub nesting: Option<Nesting>,
}

/// What a reduction computes, from the values `v[0..n]` of the right-hand side
#[derive(Clone, Debug, PartialEq)]
pub enum ProdAction {
    /// `S' -> S EOF`: accept (never reduced)
    Accept,
    /// `option(X) -> ε`: None
    OptNone,
    /// `option(X) -> X`: `Some(v[0])`
    OptSome,
    /// An empty list
    ListEmpty,
    /// `list(X) -> B`: the list of the builder `v[0]`, in order
    ListFreeze,
    /// `v[0]`
    Identity,
    /// An empty builder
    BuilderNil,
    /// A builder holding `v[0]`
    BuilderSingle,
    /// The builder `v[list]` with `v[elem]` added at the end
    BuilderCons { list: usize, elem: usize },
    User(UserAction),
}

/// A user action: the action of alternative `alt` of rule `rule`, evaluated with its slots
#[derive(Clone, Debug, PartialEq)]
pub struct UserAction {
    pub rule: usize,
    pub alt: usize,
    /// The value of each slot of the alternative (`$1`, binders)
    pub slots: Vec<Slot>,
    /// The right-hand side positions `[lo, hi)` this action covers (`$loc` of an inlined action)
    pub range: (usize, usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Slot {
    /// The value at this position of the right-hand side
    Rhs(usize),
    /// The value of an `#[inline]` rule's action, evaluated first
    Inline(UserAction),
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub name: String,
    /// `#[name = "..."]`
    pub display: Option<String>,
    pub ty: Type,
    pub inline: bool,
    pub alts: Vec<Alt>,
    /// `#[check(f)]`: the function run on the value of a parse from this start rule
    pub check: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Alt {
    pub action: Expr,
    /// The effects whose operations the action calls (sorted). (Added in IR version 3.)
    pub effects: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct Start {
    pub rule: usize,
    pub name: String,
    /// The augmented nonterminal `S'`
    pub nonterminal: usize,
    pub ty: Type,
    /// `#[check(f)]`
    pub check: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Feature {
    pub name: String,
    /// The values of an enumerated feature; empty for a boolean one (0 off, 1 on)
    pub values: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Config {
    /// The value of each feature
    pub values: Vec<usize>,
    /// Index into `Ir::tables`
    pub table: usize,
    /// Index into `Ir::lexers` (None if there are no lexers)
    pub lexer: Option<usize>,
}

/// A lexical context: `main`, or one of an `inside` declaration
#[derive(Clone, Debug)]
pub struct Context {
    pub name: String,
    /// What messages call it: its `#[name]`, or its name in backquotes. Empty for `main`
    pub shown: String,
}

/// A skip with a name, whose texts a parser gives to its caller
#[derive(Clone, Debug)]
pub struct KeptSkip {
    pub name: String,
    /// An identifier for generated code, unique among these and the terminals'
    pub ident: String,
    /// Its kind: they follow the terminals
    pub kind: usize,
}

/// A lexer DFA. State 0 is the start state, of the context `main`.
#[derive(Clone, Debug)]
pub struct Lexer {
    /// The class of each byte (256 entries)
    pub byte_class: Vec<usize>,
    pub num_classes: usize,
    /// `trans[state][class]`: the next state, or -1
    pub trans: Vec<Vec<i64>>,
    /// The same transitions as byte ranges: (first byte, last byte, next state), in byte order
    pub ranges: Vec<Vec<(u8, u8, usize)>>,
    /// Per state: -1 not accepting, -2 a skip pattern, else the terminal it accepts
    pub accept: Vec<i64>,
    /// Per state: the pattern it accepts (index into `patterns`)
    pub accept_pattern: Vec<Option<usize>>,
    pub patterns: Vec<Pattern>,
    /// The start state of each context (as `Ir::contexts`); None if it does not exist in the
    /// configurations of this lexer
    pub starts: Vec<Option<usize>>,
}

/// A pattern of a lexer. Conflicts are already resolved in the DFA (for the same length, priority
/// 0 beats 1, then the earlier pattern); the runtime takes the longest match.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub target: PatternTarget,
    pub priority: u32,
    /// The context it belongs to
    pub context: usize,
    /// What a match does to the stack of contexts
    pub step: Step,
    /// How a token's value is made from this text. It is `Terminal::convert`, unless the token is
    /// declared in several contexts
    pub convert: Option<Convert>,
}

/// What a match does to the stack of contexts
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Stay,
    /// Back to the context before, if there is one
    Leave,
    Enter(usize),
}

#[derive(Clone, Debug)]
pub enum PatternTarget {
    /// A terminal number
    Token(usize),
    /// A `skip` declaration; with a name, its index into `Ir::kept`
    Skip(Option<usize>),
}

/// The LR(1) automaton of a set of configurations
#[derive(Clone, Debug)]
pub struct Table {
    pub num_states: usize,
    /// The start state of each start rule (as `Ir::starts`)
    pub start_states: Vec<usize>,
    /// The states from this one on only reduce, all entries of their rows by the same production: a
    /// parser does it before it reads the next token. (Added in IR version 5.)
    pub reducing: usize,
    /// The productions present (the others' `#[when]` fails)
    pub productions: Vec<usize>,
    /// Per state, sorted by terminal: (terminal, code); code >= 0 shift to that state, -1
    /// accept, <= -2 reduce production -code - 2
    pub action: Vec<Vec<(usize, i64)>>,
    /// Per state, sorted by nonterminal: (nonterminal, state)
    pub goto: Vec<Vec<(usize, usize)>>,
    /// `action` packed by row displacement (`backend::action_comb`)
    pub action_comb: Comb,
    /// `goto` packed by row displacement (`backend::goto_comb`)
    pub goto_comb: Comb,
    /// GLR only: ((state, terminal), codes) of the actions besides the one in `action`
    pub glr_extra: Vec<((usize, usize), Vec<i64>)>,
    /// The symbol each state is entered on (None for start states)
    pub state_symbol: Vec<Option<Symbol>>,
    /// The kernel LR(0) items of each state: (production, dot)
    pub state_items: Vec<Vec<(usize, usize)>>,
    /// Syntax error message data of each state (`grammar::errors`)
    pub errors: ErrorTable,
    /// Per state, sorted by terminal: what to do with a token that may be a guarded occurrence
    /// there, before looking at `action`. The terminals are declared tokens, as the lexer
    /// produces them. All rows are empty without guards. (Added in IR version 3.)
    pub classify: Vec<Vec<(usize, Classify)>>,
}

/// The first step of reading a token in a state (`grammar::classify`; docs/IR.md, "Guarded
/// terminals")
#[derive(Clone, Debug, PartialEq)]
pub enum Classify {
    /// Reduce this production, then look again in the state it leads to
    Reduce(usize),
    /// Try these guards in order; the first that holds decides, and the token is plain if none does
    Guards(Vec<Try>),
}

/// A guard to try
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Try {
    /// The hidden terminal
    pub terminal: usize,
    /// Skip it unless the terminal can be shifted after the reductions it causes, simulated on the
    /// states of the stack (its action here is a reduction, whose LALR(1) lookahead may be wrong)
    pub probe: bool,
}

/// `effect E = | op(T, ...) -> R | ...`
#[derive(Clone, Debug)]
pub struct Effect {
    pub name: String,
    pub operations: Vec<Operation>,
    /// Index into `Ir::handlers`; None only if no operation of the effect is called
    pub handler: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct Operation {
    pub name: String,
    pub params: Vec<Type>,
    pub ret: Type,
}

/// `handler H(x: T = e) : E = | op(a, ...) -> x := e; r | ...`
#[derive(Clone, Debug)]
pub struct Handler {
    pub name: String,
    pub effect: usize,
    /// The variable that holds the state in the clauses (`ExprKind::Local`)
    pub state: String,
    /// The state's type
    pub ty: Type,
    /// The declared initial state
    pub init: Expr,
    /// One per operation of the effect, in the same order
    pub clauses: Vec<Clause>,
}

/// The meaning of an operation. Clauses call functions, built-ins and externs, but no operations.
#[derive(Clone, Debug)]
pub struct Clause {
    /// The variables that hold the arguments (`_`: not used)
    pub params: Vec<String>,
    /// A pair: the operation's result and the new state
    pub body: Expr,
    /// The new state is always the old one: the operation only asks
    pub keeps_state: bool,
}

/// A guarded occurrence of a token: `n=IDENT if is_typedef(n)`
#[derive(Clone, Debug)]
pub struct Guard {
    /// The hidden terminal that stands for it in the grammar
    pub terminal: usize,
    /// The terminal of the token it is an occurrence of
    pub token: usize,
    /// A `Bool`. `Slot(0)` is the token's value; `$loc` and `$loc(0)` are its location
    pub expr: Expr,
    /// The effects whose operations it calls (sorted)
    pub effects: Vec<usize>,
}

/// A sparse table packed by row displacement: row r, column c is `value[base[r] + c]` if
/// `check[base[r] + c] == r`, else empty. `check` and `value` are long enough for every column.
#[derive(Clone, Debug)]
pub struct Comb {
    pub base: Vec<usize>,
    pub check: Vec<i64>,
    pub value: Vec<i64>,
}

/// Per state (see docs/IR.md, "Syntax error messages")
#[derive(Clone, Debug)]
pub struct ErrorTable {
    /// The rules that messages call by their names ("an expression") in place of the terminals they
    /// can start with
    pub categories: Vec<Category>,
    /// The categories the state expects, in the order in which a message names them (indices into
    /// `categories`)
    pub expects: Vec<Vec<usize>>,
    /// What was just read (" after `if (...)`")
    pub ctx: Vec<String>,
    /// +t: the state is entered on an opening bracket closed by terminal t; -t: on closing bracket t
    pub bracket: Vec<i64>,
    /// Where `bracket` > 0: the category (without a name) of the terminals that can come before the closing
    /// bracket, outside of brackets within these. Else 0, and everywhere if no rule has `error`
    /// (added in IR version 13)
    pub inside: Vec<usize>,
}

#[derive(Clone, Debug)]
pub struct Category {
    pub name: String,
    pub terminals: Vec<usize>,
}

/// What repairs and recovery need, shared by all configurations
#[derive(Clone, Debug, Default)]
pub struct RepairTables {
    /// Per terminal: -1 a repair never inserts it, -2 it has no value, -3 it has one,
    /// which a repair that keeps the value cannot make up (since IR version 8), else the
    /// production (from a `#[missing]` rule, with no right-hand side) computing its value
    pub terminals: Vec<i64>,
    /// Nonterminals a repair may insert, with the production computing their value
    pub nonterminals: Vec<(usize, usize)>,
    /// Per terminal: 1 if it opens a bracket, -1 if it closes one, else 0 (added in IR version 8)
    pub brackets: Vec<i64>,
}

#[derive(Clone, Debug)]
pub struct Extern {
    pub name: String,
    pub params: Vec<Type>,
    pub ret: Type,
}

#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub params: Vec<(String, Type)>,
    pub ret: Type,
    /// It reports (directly or through functions it calls): it needs the report collector
    pub reports: bool,
    pub body: Expr,
}

/// A typed expression of an action or function body
#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub ty: Type,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    /// The value of slot i of the alternative
    Slot(usize),
    /// A variable bound by `let`, `match` or a function parameter (the innermost binding)
    Local(String),
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Unit,
    /// A constructor of a variant type; arguments in declaration order. The value's location is
    /// the `$loc` of the action (or function call) evaluating it
    Ctor { ty: TypeId, ctor: usize, args: Vec<Expr> },
    /// A record; fields in declaration order
    Record { ty: TypeId, fields: Vec<Expr> },
    Field { expr: Box<Expr>, ty: TypeId, field: usize },
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    /// `h :: t`
    Cons(Box<Expr>, Box<Expr>),
    /// `a ++ b`
    Append(Box<Expr>, Box<Expr>),
    None,
    Some(Box<Expr>),
    Call(Callee, Vec<Expr>),
    Let(Pat, Box<Expr>, Box<Expr>),
    If(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Arms in order; the first whose pattern matches and whose guard holds is taken
    Match(Box<Expr>, Vec<Arm>),
    /// A binary operator by name (DESIGN §3.5): `and`, `or` (short-circuit); `eq`, `ne`
    /// (structural, without constructors' locations); on `int`, 64-bit two's complement: `add`,
    /// `sub`, `mul` (wrapping), `div`, `rem` (truncating; errors `division by zero` and
    /// `integer overflow in division`), `bit_and`, `bit_or`, `bit_xor`, `shl` (logical), `shr`
    /// (arithmetic; a count outside 0..63 is the error `shift count out of range: N`), and the
    /// comparisons `lt`, `le`, `gt`, `ge`. A backend must reject an operator it does not know:
    /// later IRs may add operators without changing `IR_VERSION`.
    Binary(String, Box<Expr>, Box<Expr>),
    Not(Box<Expr>),
    /// A unary operator on `int` by name: `neg` (wrapping) or `bit_not`
    Unary(String, Box<Expr>),
    /// An action error: its message and its location, evaluated in this order. `fail(msg)` has the
    /// location `Loc(None)`.
    Fail(Box<Expr>, Box<Expr>),
    /// `$loc` (None) or `$loc(slot)`
    Loc(Option<usize>),
}

/// What a call calls
#[derive(Clone, Debug, PartialEq)]
pub enum Callee {
    /// A built-in function by name (`parse_int`, `concat`, `map_get`, ...; docs/IR.md lists them)
    Builtin(String),
    Extern(usize),
    Function(usize),
    /// Operation `op` of effect `effect`: run clause `op` of the effect's handler on the arguments
    /// and the handler's current state; its value is the operation's result, and the new state
    /// becomes the current one. Only in actions and guards. (Added in IR version 3.)
    Operation { effect: usize, op: usize },
    /// `error(...)`, `warning(...)`, `none(...)`: a report at this default level (`none`,
    /// `warning`, `error`); arguments: (`Option<Diagnostic>`, message, location), the message and
    /// location evaluated only if the report is kept
    Report(String),
}

#[derive(Clone, Debug)]
pub struct Arm {
    pub pat: Pat,
    pub guard: Option<Expr>,
    pub body: Expr,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Pat {
    Wild,
    Var(String),
    Int(i64),
    Str(String),
    Bool(bool),
    Unit,
    Tuple(Vec<Pat>),
    /// Arguments in declaration order
    Ctor { ty: TypeId, ctor: usize, args: Vec<Pat> },
    Record { ty: TypeId, fields: Vec<Pat> },
    /// The empty list
    Nil,
    Cons(Box<Pat>, Box<Pat>),
    None,
    Some(Box<Pat>),
    /// `x@p`: binds the value to x and matches p
    As(String, Box<Pat>),
}

// ---------------- Building ----------------

fn ty(t: &Ty) -> Type {
    match t {
        Ty::Int => Type::Int,
        Ty::Float => Type::Float,
        Ty::Bool => Type::Bool,
        Ty::String => Type::String,
        Ty::Loc => Type::Loc,
        // Type variables left after checking are unconstrained (e.g. `[]`); any type does
        Ty::Unit | Ty::Var(_) | Ty::Error => Type::Unit,
        Ty::Named(id) => Type::Named(id.0 as usize),
        Ty::List(x) => Type::List(Box::new(ty(x))),
        Ty::Option(x) => Type::Option(Box::new(ty(x))),
        Ty::Tuple(xs) => Type::Tuple(xs.iter().map(ty).collect()),
        Ty::Map(k, v) => Type::Map(Box::new(ty(k)), Box::new(ty(v))),
    }
}

fn sym(s: GSym) -> Symbol {
    match s {
        GSym::T(t) => Symbol::T(t),
        GSym::N(n) => Symbol::N(n),
    }
}

fn level_name(l: crate::elab::Level) -> String {
    l.name().to_string()
}

fn binop(op: crate::ast::BinOp) -> &'static str {
    use crate::ast::BinOp;
    match op {
        BinOp::Eq => "eq",
        BinOp::Ne => "ne",
        BinOp::And => "and",
        BinOp::Or => "or",
        BinOp::Add => "add",
        BinOp::Sub => "sub",
        BinOp::Mul => "mul",
        BinOp::Div => "div",
        BinOp::Rem => "rem",
        BinOp::BitAnd => "bit_and",
        BinOp::BitOr => "bit_or",
        BinOp::BitXor => "bit_xor",
        BinOp::Shl => "shl",
        BinOp::Shr => "shr",
        BinOp::Lt => "lt",
        BinOp::Le => "le",
        BinOp::Gt => "gt",
        BinOp::Ge => "ge",
    }
}

fn unop(op: crate::ast::UnOp) -> &'static str {
    match op {
        crate::ast::UnOp::Neg => "neg",
        crate::ast::UnOp::BitNot => "bit_not",
    }
}

/// The IR of a typed expression
pub fn expr(e: &TExpr) -> Expr {
    let b = |x: &TExpr| Box::new(expr(x));
    let many = |xs: &[TExpr]| xs.iter().map(expr).collect::<Vec<_>>();
    let kind = match &e.kind {
        TExprKind::Comp(..) => unreachable!("replaced by `desugar`"),
        TExprKind::Var(VarRef::Slot(i)) => ExprKind::Slot(*i),
        TExprKind::Var(VarRef::Local(x)) => ExprKind::Local(x.clone()),
        TExprKind::Int(n) => ExprKind::Int(*n),
        TExprKind::Float(f) => ExprKind::Float(*f),
        TExprKind::Str(s) => ExprKind::Str(s.clone()),
        TExprKind::Bool(v) => ExprKind::Bool(*v),
        TExprKind::Unit => ExprKind::Unit,
        TExprKind::Ctor { ty, ctor, args } => ExprKind::Ctor { ty: ty.0 as usize, ctor: *ctor, args: many(args) },
        TExprKind::Record { ty, fields } => ExprKind::Record { ty: ty.0 as usize, fields: many(fields) },
        TExprKind::Field { expr: x, ty, field } => ExprKind::Field { expr: b(x), ty: ty.0 as usize, field: *field },
        TExprKind::Tuple(xs) => ExprKind::Tuple(many(xs)),
        TExprKind::List(xs) => ExprKind::List(many(xs)),
        TExprKind::Cons(h, t) => ExprKind::Cons(b(h), b(t)),
        TExprKind::Append(x, y) => ExprKind::Append(b(x), b(y)),
        TExprKind::None => ExprKind::None,
        TExprKind::Some(x) => ExprKind::Some(b(x)),
        TExprKind::Call(callee, args) => {
            let c = match callee {
                TCallee::Builtin(Builtin::IntOfBase) => Callee::Builtin("parse_int_base".to_string()),
                TCallee::Builtin(Builtin::FloatOfHex) => Callee::Builtin("parse_hex_float".to_string()),
                TCallee::Builtin(bi) => Callee::Builtin(bi.name().to_string()),
                TCallee::Extern(i) => Callee::Extern(*i),
                TCallee::Fun(f) => Callee::Function(*f),
                TCallee::Op { effect, op } => Callee::Operation { effect: *effect, op: *op },
                TCallee::Report(l) => Callee::Report(level_name(*l)),
            };
            ExprKind::Call(c, many(args))
        }
        TExprKind::Let(p, x, y) => ExprKind::Let(pat(p), b(x), b(y)),
        TExprKind::If(c, t, f) => ExprKind::If(b(c), b(t), b(f)),
        TExprKind::Match(s, arms) => ExprKind::Match(b(s), arms.iter().map(arm).collect()),
        TExprKind::Binary(op, x, y) => ExprKind::Binary(binop(*op).to_string(), b(x), b(y)),
        TExprKind::Not(x) => ExprKind::Not(b(x)),
        TExprKind::Unary(op, x) => ExprKind::Unary(unop(*op).to_string(), b(x)),
        TExprKind::Fail(m, l) => ExprKind::Fail(b(m), b(l)),
        TExprKind::Loc(s) => ExprKind::Loc(*s),
    };
    Expr { kind, ty: ty(&e.ty) }
}

fn arm(a: &TArm) -> Arm {
    Arm { pat: pat(&a.pat), guard: a.guard.as_ref().map(expr), body: expr(&a.body) }
}

/// The IR of a pattern
pub fn pat(p: &TPat) -> Pat {
    let b = |x: &TPat| Box::new(pat(x));
    let many = |xs: &[TPat]| xs.iter().map(pat).collect::<Vec<_>>();
    match p {
        TPat::Wild => Pat::Wild,
        TPat::Var(x) => Pat::Var(x.clone()),
        TPat::Int(n) => Pat::Int(*n),
        TPat::Str(s) => Pat::Str(s.clone()),
        TPat::Bool(v) => Pat::Bool(*v),
        TPat::Unit => Pat::Unit,
        TPat::Tuple(xs) => Pat::Tuple(many(xs)),
        TPat::Ctor { ty, ctor, args } => Pat::Ctor { ty: ty.0 as usize, ctor: *ctor, args: many(args) },
        TPat::Record { ty, fields } => Pat::Record { ty: ty.0 as usize, fields: many(fields) },
        TPat::Nil => Pat::Nil,
        TPat::Cons(h, t) => Pat::Cons(b(h), b(t)),
        TPat::None => Pat::None,
        TPat::Some(x) => Pat::Some(b(x)),
        TPat::As(x, q) => Pat::As(x.clone(), b(q)),
    }
}

fn user_action(u: &crate::grammar::UserAction) -> UserAction {
    UserAction {
        rule: u.rule,
        alt: u.alt,
        slots: u
            .slots
            .iter()
            .map(|s| match s {
                crate::grammar::SlotSrc::Rhs(i) => Slot::Rhs(*i),
                crate::grammar::SlotSrc::Inline(inner) => Slot::Inline(user_action(inner)),
            })
            .collect(),
        range: u.range,
    }
}

fn fields(fs: &[crate::elab::types::Field]) -> Vec<Field> {
    fs.iter().map(|f| Field { name: Some(f.name.clone()), ty: ty(&f.ty) }).collect()
}

/// Build the IR.
pub fn build(c: &Checked, g: &Grammar, v: &Variants) -> Ir {
    use crate::grammar::ProdAction as PA;
    let types = c
        .types
        .decls
        .iter()
        .map(|d| TypeDef {
            name: d.name.clone(),
            kind: match &d.kind {
                TypeKind::Variant(cs) => TypeDefKind::Variant(
                    cs.iter()
                        .map(|ct| match &ct.payload {
                            Payload::None => CtorDef { name: ct.name.clone(), fields: vec![], labeled: false, own_loc: None },
                            Payload::Tuple(ts) => CtorDef { name: ct.name.clone(), fields: ts.iter().map(|t| Field { name: None, ty: ty(t) }).collect(), labeled: false, own_loc: None },
                            Payload::Record(fs) => CtorDef {
                                name: ct.name.clone(),
                                fields: fields(fs),
                                labeled: true,
                                own_loc: fs.iter().position(|f| f.name == "loc" && f.ty == Ty::Loc),
                            },
                        })
                        .collect(),
                ),
                TypeKind::Record(fs) => TypeDefKind::Record(fields(fs)),
                TypeKind::Pending => TypeDefKind::Record(vec![]),
            },
            builtin: d.builtin,
            is_enum: d.is_enum(),
        })
        .collect();
    let idents = crate::backend::terminal_idents(g, c);
    let convert = |cv: crate::elab::Convert| match cv {
        crate::elab::Convert::Identity => Convert::Identity,
        crate::elab::Convert::Builtin(b) => Convert::Builtin(b.name().to_string()),
        crate::elab::Convert::Extern(e) => Convert::Extern(e),
        crate::elab::Convert::Expr(k) => Convert::Expr(expr(&c.token_values[k])),
    };
    let terminals = g
        .terminals
        .iter()
        .enumerate()
        .map(|(i, t)| {
            // A hidden terminal has a token of the elaborated spec, but not one of the user's
            let tok = i.checked_sub(crate::grammar::FIRST_TOKEN).filter(|_| t.guarded.is_none()).map(|k| (k, &c.tokens[k]));
            Terminal {
                name: if i == 0 { "end of input".to_string() } else { t.shown().to_string() },
                ident: idents[i].clone(),
                ty: ty(&t.ty),
                has_value: t.has_value,
                token: tok.map(|(k, _)| k),
                token_name: tok.and_then(|(_, tk)| tk.name.clone()),
                literal: tok.and_then(|(_, tk)| tk.literal.clone()),
                convert: tok.and_then(|(_, tk)| tk.convert.map(convert)),
                external: tok.is_some_and(|(_, tk)| tk.pattern.is_none()),
                guard: t.guarded.map(|(_, k)| k),
            }
        })
        .collect();
    let names = crate::backend::nonterm_names(c, g);
    let nonterminals = g
        .nonterms
        .iter()
        .zip(names)
        .map(|(n, display)| Nonterminal {
            name: n.name.clone(),
            display,
            ty: ty(&n.ty),
            kind: match &n.kind {
                NontermKind::Rule(r) => NonterminalKind::Rule(*r),
                NontermKind::Macro(m, _) => NonterminalKind::Macro(m.name().to_string()),
                NontermKind::Builder { .. } => NonterminalKind::Builder,
                NontermKind::Start(r) => NonterminalKind::Start(*r),
            },
        })
        .collect();
    let nesting = nesting::nesting(g, &mut crate::lower::lower(c, g, false));
    let productions = g
        .prods
        .iter()
        .zip(nesting)
        .map(|(p, nesting)| Production {
            lhs: p.lhs,
            rhs: p.rhs.iter().map(|&s| sym(s)).collect(),
            action: match &p.action {
                PA::Accept => ProdAction::Accept,
                PA::OptNone => ProdAction::OptNone,
                PA::OptSome => ProdAction::OptSome,
                PA::ListEmpty => ProdAction::ListEmpty,
                PA::ListFreeze => ProdAction::ListFreeze,
                PA::Identity => ProdAction::Identity,
                PA::BuilderNil => ProdAction::BuilderNil,
                PA::BuilderSingle => ProdAction::BuilderSingle,
                PA::BuilderCons { list, elem } => ProdAction::BuilderCons { list: *list, elem: *elem },
                PA::User(u) => ProdAction::User(user_action(u)),
            },
            prefer: p.prefer,
            nesting,
        })
        .collect();
    let rules = c
        .rules
        .iter()
        .map(|r| Rule {
            name: r.name.clone(),
            display: r.display.clone(),
            ty: ty(&r.ty),
            inline: r.inline,
            alts: r.alts.iter().map(|a| Alt { action: expr(&a.action), effects: a.effects.clone() }).collect(),
            check: r.check,
        })
        .collect();
    let starts = g
        .starts
        .iter()
        .map(|&(r, n)| Start { rule: r, name: c.rules[r].name.clone(), nonterminal: n, ty: ty(&c.rules[r].ty), check: c.rules[r].check })
        .collect();
    let configs = v
        .configs
        .iter()
        .enumerate()
        .map(|(k, vals)| Config {
            values: vals.clone(),
            table: v.by_config[k],
            lexer: if c.lexers.is_empty() { None } else { Some(c.lexer_by_config.get(k).copied().unwrap_or(0)) },
        })
        .collect();
    let lexers = c.lexers.iter().map(|l| lexer(c, l, &convert)).collect();
    let contexts = c.contexts.iter().enumerate().map(|(k, x)| Context { name: x.name.clone(), shown: if k == 0 { String::new() } else { x.show() } }).collect();
    let kept = c.kept.iter().zip(&idents[g.terminals.len()..]).enumerate().map(|(k, (n, i))| KeptSkip { name: n.clone(), ident: i.clone(), kind: g.terminals.len() + k }).collect();
    let tables = v.tables.iter().map(|(rg, t)| table(c, rg, t)).collect();
    let r = crate::backend::repair_tables(c, g);
    Ir {
        version: IR_VERSION,
        name: c.name.clone(),
        module: crate::backend::snake_case(&c.name),
        glr: c.glr,
        repair: c.repair,
        types,
        syntax_error_type: c.syntax_error_type.0 as usize,
        diagnostic_type: c.diagnostic_type.map(|t| t.0 as usize),
        diagnostics: c.diagnostics.iter().map(|d| DiagnosticDef { name: d.name.clone(), kebab: d.kebab(), code: d.code.clone(), ctor: d.ctor }).collect(),
        terminals,
        nonterminals,
        productions,
        rules,
        starts,
        features: c.features.iter().map(|f| Feature { name: f.name.clone(), values: f.values.clone() }).collect(),
        strides: crate::backend::feature_strides(c),
        configs,
        lexer_varies: c.tokens_vary,
        lexers,
        contexts,
        kept,
        tables,
        repair_tables: RepairTables { terminals: r.terms, nonterminals: r.nts, brackets: r.brackets },
        externs: c.externs.iter().map(|e| Extern { name: e.name.clone(), params: e.params.iter().map(ty).collect(), ret: ty(&e.ret) }).collect(),
        functions: c
            .funs
            .iter()
            .map(|f| Function { name: f.name.clone(), params: f.params.iter().map(|(n, t)| (n.clone(), ty(t))).collect(), ret: ty(&f.ret), reports: f.reports, body: expr(&f.body) })
            .collect(),
        effects: c
            .effects
            .iter()
            .map(|e| Effect {
                name: e.name.clone(),
                operations: e.ops.iter().map(|o| Operation { name: o.name.clone(), params: o.params.iter().map(ty).collect(), ret: ty(&o.ret) }).collect(),
                handler: e.handler,
            })
            .collect(),
        handlers: c
            .handlers
            .iter()
            .map(|h| Handler {
                name: h.name.clone(),
                effect: h.effect,
                state: h.state.clone(),
                ty: ty(&h.ty),
                init: expr(&h.init),
                clauses: h.clauses.iter().enumerate().map(|(k, cl)| Clause { params: cl.params.clone(), body: expr(&cl.body), keeps_state: h.keeps_state(k) }).collect(),
            })
            .collect(),
        guards: c
            .guards
            .iter()
            .map(|x| Guard { terminal: x.hidden + crate::grammar::FIRST_TOKEN, token: x.token + crate::grammar::FIRST_TOKEN, expr: expr(&x.expr), effects: x.effects.clone() })
            .collect(),
        locales: c
            .locales
            .iter()
            .map(|l| Locale { name: l.name.clone(), messages: l.entries.iter().map(|e| (e.key.clone(), e.text.clone())).collect() })
            .collect(),
        dialects: crate::grammar::dialects::dialects(c, g, v).map(|d| Dialects {
            conditions: d.conditions.into_iter().map(|w| Condition { what: w.what, text: w.text, holds: w.holds }).collect(),
            productions: d.prod_when.into_iter().zip(d.prod_live).collect(),
            terminals: d.term_when,
            skips: c.lexers.iter().map(|l| l.decls.iter().map(|&k| d.skip_when[k]).collect()).collect(),
            tries: d.tries,
        }),
    }
}

fn lexer(c: &Checked, l: &crate::elab::LexerInfo, convert: &dyn Fn(crate::elab::Convert) -> Convert) -> Lexer {
    let d = &l.dfa;
    let trans: Vec<Vec<i64>> = d.trans.iter().map(|row| row.iter().map(|t| t.map_or(-1, |t| t as i64)).collect()).collect();
    let ranges = trans
        .iter()
        .map(|row| {
            let mut out: Vec<(u8, u8, usize)> = Vec::new();
            for b in 0..=255u8 {
                let t = row[d.byte_class[b as usize] as usize];
                if t < 0 {
                    continue;
                }
                match out.last_mut() {
                    Some(last) if last.2 == t as usize && last.1 as usize + 1 == b as usize => last.1 = b,
                    _ => out.push((b, b, t as usize)),
                }
            }
            out
        })
        .collect();
    let accept = d
        .accept
        .iter()
        .map(|a| match a.map(|p| l.targets[p]) {
            None => -1,
            Some(LexTarget::Skip(_)) => -2,
            Some(LexTarget::Token(k)) => (k + crate::grammar::FIRST_TOKEN) as i64,
        })
        .collect();
    let patterns = l
        .decls
        .iter()
        .map(|&d| {
            let d = &c.lex[d];
            Pattern {
                target: match d.target {
                    LexTarget::Token(k) => PatternTarget::Token(k + crate::grammar::FIRST_TOKEN),
                    LexTarget::Skip(k) => PatternTarget::Skip(k),
                },
                priority: if d.literal { 0 } else { 1 },
                context: d.context,
                step: match d.step {
                    crate::elab::contexts::Step::Stay => Step::Stay,
                    crate::elab::contexts::Step::Leave => Step::Leave,
                    crate::elab::contexts::Step::Enter(x) => Step::Enter(x),
                },
                convert: d.convert.map(convert),
            }
        })
        .collect();
    Lexer { byte_class: d.byte_class.iter().map(|&x| x as usize).collect(), num_classes: d.num_classes, trans, ranges, accept, accept_pattern: d.accept.clone(), patterns, starts: l.starts.clone() }
}

fn table(c: &Checked, g: &Grammar, t: &crate::grammar::lalr::Tables) -> Table {
    let comb = |x: crate::backend::Comb| Comb { base: x.base, check: x.check, value: x.value };
    let ei = crate::backend::error_info(c, g, t);
    Table {
        num_states: t.states.len(),
        start_states: t.start_states.clone(),
        reducing: t.reducing,
        productions: {
            let mut ps: Vec<usize> = g.live_prods().collect();
            ps.sort();
            ps
        },
        action: t.action.iter().map(|row| row.iter().map(|(&k, a)| (k, crate::backend::action_code(a))).collect()).collect(),
        goto: t.goto.iter().map(|row| row.iter().map(|(&n, &s)| (n, s)).collect()).collect(),
        action_comb: comb(crate::backend::action_comb(g, t)),
        goto_comb: comb(crate::backend::goto_comb(g, t)),
        glr_extra: crate::backend::glr_extra(c, t),
        state_symbol: t.states.iter().map(|st| st.kernel.iter().find(|&&(_, d)| d > 0).map(|&(p, d)| sym(g.prods[p].rhs[d - 1]))).collect(),
        state_items: t.states.iter().map(|st| st.kernel.clone()).collect(),
        errors: ErrorTable {
            categories: ei.categories.into_iter().map(|x| Category { name: x.name, terminals: x.terminals }).collect(),
            expects: ei.expects,
            ctx: ei.ctx,
            bracket: ei.bracket,
            inside: ei.inside,
        },
        classify: t
            .steps
            .iter()
            .map(|row| {
                row.iter()
                    .map(|(&k, s)| {
                        let step = match s {
                            crate::grammar::classify::Step::Reduce(p) => Classify::Reduce(*p),
                            crate::grammar::classify::Step::Guards(ys) => Classify::Guards(ys.iter().map(|y| Try { terminal: y.terminal, probe: y.probe }).collect()),
                        };
                        (k, step)
                    })
                    .collect()
            })
            .collect(),
    }
}

/// `polypact ir`: write the IR of a checked spec as an S-expression or JSON, laid out by `layout`.
pub fn command(c: &Checked, g: &Grammar, v: Variants, json: bool, layout: &crate::interp::Layout, out: Option<&str>) -> std::process::ExitCode {
    let ir = build(c, g, &v);
    let t = tree::to_tree(&ir);
    let mut text = if json { t.json(layout) } else { t.sexp(layout) };
    text.push('\n');
    write_out(&text, out)
}

/// `polypact ir --code`: the lowered actions as text
pub fn code_command(c: &Checked, g: &Grammar, out: Option<&str>) -> std::process::ExitCode {
    write_out(&text::code(&crate::lower::lower(c, g, false)), out)
}

/// Write the text to a file, or standard output
pub fn write_out(text: &str, out: Option<&str>) -> std::process::ExitCode {
    use std::process::ExitCode;
    match out {
        None | Some("-") => {
            crate::diag::write_to(std::io::stdout(), format_args!("{}", text));
            ExitCode::SUCCESS
        }
        Some(path) => match crate::files::write_named(std::path::Path::new(path), text) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                crate::report!("error: cannot write {}: {}", path, e);
                ExitCode::from(2)
            }
        },
    }
}
