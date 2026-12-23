// ---------------------------------------------------------------------------
// polyacc runtime (Rust). Generated code; do not edit.
// ---------------------------------------------------------------------------

/// A source position. `offset` is a UTF-8 byte offset; `line` / `col` are 1-based (`col` counts characters).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Pos {
    pub offset: usize,
    pub line: usize,
    pub col: usize,
}

impl fmt::Display for Pos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line, self.col)
    }
}

/// Half-open range [start, end).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Loc {
    pub start: Pos,
    pub end: Pos,
}

impl fmt::Display for Loc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.start, self.end)
    }
}

pub const START_POS: Pos = Pos { offset: 0, line: 1, col: 1 };
pub const NO_LOC: Loc = Loc { start: START_POS, end: START_POS };

/// Immutable list (cheap to clone).
pub type List<T> = Rc<[T]>;

/// One lexical, syntax, or semantic-action error.
/// It is also the value of the `error` symbol in actions (the spec type `SyntaxError`).
/// `found` is the display name of the offending token ("" for action errors).
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub loc: Loc,
    pub message: String,
    pub expected: List<String>,
    pub found: String,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.loc.start, self.message)
    }
}

impl std::error::Error for SyntaxError {}

/// The level of a report of a `#[check]` function (SARIF's levels; 1 is kept for `note`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    /// Not reported
    None = 0,
    Warning = 2,
    Error = 3,
}

impl Level {
    /// `none`, `warning` or `error`
    pub fn name(self) -> &'static str {
        match self {
            Level::None => "none",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }

    /// The level named `none`, `warning` or `error`
    pub fn from_name(s: &str) -> Option<Level> {
        [Level::None, Level::Warning, Level::Error].into_iter().find(|l| l.name() == s)
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A `diagnostic` declaration: its code ("" if it has none) and its name in kebab-case
/// (`duplicate-case`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DiagnosticInfo {
    pub code: &'static str,
    pub name: &'static str,
}

/// What a `#[check]` function reported (`error(d, msg, loc: l)`): the level (never `None`), the
/// diagnostic if one was given (`D` is the spec's `Diagnostic` type), the message and where.
#[derive(Clone, Debug)]
pub struct Report<D = ()> {
    pub level: Level,
    pub diagnostic: Option<D>,
    pub message: String,
    pub loc: Loc,
}

/// The collector of the reports of a `#[check]` function, passed to the functions that report.
/// `level_of` gives the level a diagnostic is overridden to, if any.
pub struct TyReporter<'a, D> {
    level_of: &'a dyn Fn(&D) -> Option<Level>,
    out: std::cell::RefCell<Vec<Report<D>>>,
}

impl<'a, D> TyReporter<'a, D> {
    fn new(level_of: &'a dyn Fn(&D) -> Option<Level>) -> Self {
        TyReporter { level_of, out: std::cell::RefCell::new(vec![]) }
    }

    /// The level of a report of `diagnostic` at `level`: the override, if any (`None`: dropped).
    fn level(&self, level: Level, diagnostic: Option<&D>) -> Level {
        diagnostic.and_then(|d| (self.level_of)(d)).unwrap_or(level)
    }

    /// Record a report at the level `level()` gave (the message is built only then).
    fn add(&self, level: Level, diagnostic: Option<D>, message: String, loc: Loc) {
        self.out.borrow_mut().push(Report { level, diagnostic, message, loc });
    }

    /// The reports, in the order they were made; an error raised in the check function (`r`)
    /// is the last, at level `Error`.
    fn finish(self, r: TyResult<()>) -> Vec<Report<D>> {
        let mut out = self.out.into_inner();
        if let Err(e) = r {
            out.push(Report { level: Level::Error, diagnostic: None, message: e.message, loc: e.loc });
        }
        out
    }
}

/// Result of a recovering parse. `accepted` is false when recovery failed (`value` is then None).
/// `errors` lists every reported error in input order. `diagnostics` holds what the start rule's
/// `#[check]` function reported, in the order it reported them.
#[derive(Clone, Debug)]
pub struct ParseResult<T, D = ()> {
    pub value: Option<T>,
    pub errors: Vec<SyntaxError>,
    pub accepted: bool,
    pub diagnostics: Vec<Report<D>>,
}

impl<T, D> ParseResult<T, D> {
    /// Accepted without any error or error-level report.
    pub fn ok(&self) -> bool {
        self.accepted && self.errors.is_empty() && self.diagnostics.iter().all(|r| r.level != Level::Error)
    }
}

/// A semantic value on the parser stack.
pub type Value = Rc<dyn Any>;

/// One token. `kind` is a `TOK_*` constant; kind 1 (ERROR) carries a `SyntaxError`.
#[derive(Clone)]
pub struct Token {
    pub kind: usize,
    pub value: Value,
    pub loc: Loc,
    pub text: String,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Token({}, {:?}, {})", self.kind, self.text, self.loc)
    }
}

impl Token {
    /// A token with a typed value.
    pub fn new<T: 'static>(kind: usize, value: T, loc: Loc, text: &str) -> Token {
        Token { kind, value: Rc::new(value), loc, text: text.to_string() }
    }
}

/// Error raised by a semantic action or a conversion function.
#[derive(Clone, Debug)]
pub struct ActionError {
    pub message: String,
    pub loc: Loc,
}

type TyResult<T> = Result<T, ActionError>;

fn ty_err(message: &str, loc: Loc) -> ActionError {
    ActionError { message: message.to_string(), loc }
}

fn ty_get<T: Clone + 'static>(v: &Value) -> T {
    v.downcast_ref::<T>().expect("polyacc: unexpected value type on the stack").clone()
}

/// An action error as a syntax error (an error raised by a `#[check]` function).
fn ty_action_error(e: ActionError) -> SyntaxError {
    SyntaxError { loc: e.loc, message: e.message, expected: Rc::from(vec![]), found: String::new() }
}

/// The error of a non-recovering parse at an error-level report.
fn ty_report_error<D>(r: &Report<D>) -> SyntaxError {
    SyntaxError { loc: r.loc, message: r.message.clone(), expected: Rc::from(vec![]), found: String::new() }
}

fn ty_val<T: 'static>(v: T) -> Value {
    Rc::new(v)
}

fn ty_unit() -> Value {
    // One shared value per thread: tokens without a value and markers are common
    thread_local!(static TY_UNIT: Value = Rc::new(()));
    TY_UNIT.with(|u| u.clone())
}

/// A list as a suffix of a shared one: a function's list parameter and the tail of `[x, ..rest]`,
/// so that walking down a list copies nothing
#[derive(Clone)]
struct TyTail<T> {
    all: List<T>,
    off: usize,
}

impl<T: Clone> TyTail<T> {
    fn of(all: List<T>) -> Self {
        TyTail { all, off: 0 }
    }

    /// The elements after the first k (k at most the length)
    fn skip(&self, k: usize) -> Self {
        TyTail { all: self.all.clone(), off: self.off + k }
    }

    /// As a list (a copy unless it is a whole list)
    fn list(&self) -> List<T> {
        if self.off == 0 {
            self.all.clone()
        } else {
            Rc::from(&self.all[self.off..])
        }
    }
}

impl<T> std::ops::Deref for TyTail<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.all[self.off..]
    }
}

fn ty_cons<T: Clone>(h: T, t: &List<T>) -> List<T> {
    std::iter::once(h).chain(t.iter().cloned()).collect()
}

fn ty_append<T: Clone>(a: &List<T>, b: &List<T>) -> List<T> {
    a.iter().chain(b.iter()).cloned().collect()
}

fn ty_rev<T: Clone>(a: &List<T>) -> List<T> {
    a.iter().rev().cloned().collect()
}

// The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign
// of a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
// outside 0..63 are errors.
fn ty_int_div(a: i64, b: i64, loc: Loc) -> TyResult<i64> {
    match b {
        0 => Err(ty_err("division by zero", loc)),
        -1 if a == i64::MIN => Err(ty_err("integer overflow in division", loc)),
        _ => Ok(a / b),
    }
}

fn ty_int_rem(a: i64, b: i64, loc: Loc) -> TyResult<i64> {
    if b == 0 { Err(ty_err("division by zero", loc)) } else { Ok(a.wrapping_rem(b)) }
}

fn ty_int_shl(a: i64, b: i64, loc: Loc) -> TyResult<i64> {
    if (0..64).contains(&b) { Ok(a.wrapping_shl(b as u32)) } else { Err(ty_err(&format!("shift count out of range: {}", b), loc)) }
}

fn ty_int_shr(a: i64, b: i64, loc: Loc) -> TyResult<i64> {
    if (0..64).contains(&b) { Ok(a >> b) } else { Err(ty_err(&format!("shift count out of range: {}", b), loc)) }
}

fn ty_chars(s: &str) -> List<String> {
    s.chars().map(|c| c.to_string()).collect()
}

fn ty_char_code(s: &str) -> i64 {
    s.chars().next().map_or(-1, |c| c as i64)
}

fn ty_char_of(n: i64) -> String {
    u32::try_from(n).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}').to_string()
}

fn ty_concat(a: &List<String>) -> String {
    a.concat()
}

fn ty_is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn ty_int_of_string(s: &str, loc: Loc) -> TyResult<i64> {
    if !ty_is_digits(s.strip_prefix('-').unwrap_or(s)) {
        return Err(ty_err(&format!("parse_int: invalid integer {}", ty_py_repr(s)), loc));
    }
    s.parse::<i64>().map_err(|_| ty_err(&format!("parse_int: integer out of range {}", ty_py_repr(s)), loc))
}

/// `[0-9]+(\.[0-9]*)? | \.[0-9]+`, then an optional exponent
fn ty_is_float_syntax(s: &[u8]) -> bool {
    let mut i = 0;
    let digits = |i: &mut usize| {
        let j = *i;
        while *i < s.len() && s[*i].is_ascii_digit() {
            *i += 1;
        }
        *i - j
    };
    let mut m = digits(&mut i);
    if i < s.len() && s[i] == b'.' {
        i += 1;
        m += digits(&mut i);
    }
    if m == 0 {
        return false;
    }
    if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
        i += 1;
        if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return false;
        }
    }
    i == s.len()
}

fn ty_float_of_string(s: &str, loc: Loc) -> TyResult<f64> {
    let t = s.strip_prefix(['+', '-']).unwrap_or(s);
    if !ty_is_float_syntax(t.as_bytes()) {
        return Err(ty_err(&format!("parse_float: invalid float {}", ty_py_repr(s)), loc));
    }
    s.parse::<f64>().map_err(|_| ty_err(&format!("parse_float: invalid float {}", ty_py_repr(s)), loc))
}

/// Quote a string the way Python's repr does (for messages identical across languages).
fn ty_py_repr(s: &str) -> String {
    let q = if s.contains('\'') && !s.contains('"') { '"' } else { '\'' };
    let mut b = String::new();
    b.push(q);
    for r in s.chars() {
        match r {
            '\\' => b.push_str("\\\\"),
            '\n' => b.push_str("\\n"),
            '\t' => b.push_str("\\t"),
            '\r' => b.push_str("\\r"),
            r if r == q => {
                b.push('\\');
                b.push(r);
            }
            r if (r as u32) < 0x20 || r as u32 == 0x7f => b.push_str(&format!("\\x{:02x}", r as u32)),
            r => b.push(r),
        }
    }
    b.push(q);
    b
}

/// Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol.
fn ty_range_loc(locs: &[Loc], lo: usize, hi: usize, loc: Loc) -> Loc {
    if lo < hi {
        return Loc { start: locs[lo].start, end: locs[hi - 1].end };
    }
    let p = if lo > 0 { locs[lo - 1].end } else { loc.start };
    Loc { start: p, end: p }
}

// ---------------- Lexing ----------------

// TyConvertFn (the lexer's conversion of a token's text to its value) is defined by the includer.

struct TyLexTables {
    byte_class: &'static [u16],
    num_classes: usize,
    trans: &'static [i32],
    // -1: not accepting, -2: skip, >= 0: terminal
    accept: &'static [i32],
    convert: TyConvertFn,
}

fn ty_advance(data: &[u8], pos: Pos, n: usize) -> Pos {
    let (mut line, mut col) = (pos.line, pos.col);
    let end = pos.offset + n;
    for &b in &data[pos.offset..end] {
        if b == b'\n' {
            line += 1;
            col = 1;
        } else if b & 0xC0 != 0x80 {
            col += 1;
        }
    }
    Pos { offset: end, line, col }
}

fn ty_lex(t: &TyLexTables, text: &str, x: &dyn Externs) -> Vec<Token> {
    let data = text.as_bytes();
    let n = data.len();
    let mut out = Vec::new();
    let mut pos = START_POS;
    while pos.offset < n {
        let start = pos.offset;
        let mut state = 0usize;
        let mut i = start;
        let (mut last_len, mut last_acc) = (usize::MAX, -1i32);
        loop {
            let a = t.accept[state];
            if a != -1 && i > start {
                last_len = i - start;
                last_acc = a;
            }
            if i >= n {
                break;
            }
            let nxt = t.trans[state * t.num_classes + t.byte_class[data[i] as usize] as usize];
            if nxt < 0 {
                break;
            }
            state = nxt as usize;
            i += 1;
        }
        if last_len == usize::MAX {
            // Lexical error: skip one character and hand an error token to the parser
            let ch = text[start..].chars().next().unwrap();
            let end = ty_advance(data, pos, ch.len_utf8());
            let loc = Loc { start: pos, end };
            let r = ty_py_repr(&ch.to_string());
            let info = SyntaxError { loc, message: format!("unexpected character {}", r), expected: Rc::from(vec![]), found: r };
            out.push(Token { kind: 1, value: Rc::new(info), loc, text: ch.to_string() });
            pos = end;
            continue;
        }
        let end = ty_advance(data, pos, last_len);
        if last_acc >= 0 {
            let lexeme = &text[start..end.offset];
            let loc = Loc { start: pos, end };
            let kind = last_acc as usize;
            match (t.convert)(kind, lexeme, loc, x) {
                None => out.push(Token { kind, value: ty_unit(), loc, text: lexeme.to_string() }),
                Some(Ok(v)) => out.push(Token { kind, value: v, loc, text: lexeme.to_string() }),
                Some(Err(e)) => {
                    let info = SyntaxError { loc: e.loc, message: e.message, expected: Rc::from(vec![]), found: ty_py_repr(lexeme) };
                    out.push(Token { kind: 1, value: Rc::new(info), loc, text: lexeme.to_string() });
                }
            }
        }
        pos = end;
    }
    out.push(Token { kind: 0, value: ty_unit(), loc: Loc { start: pos, end: pos }, text: String::new() });
    out
}

// ---------------- Parsing (checkpoint style) ----------------

// TyActionFn (a production's action) is defined by the includer: a fn pointer in generated
// parsers, a closure in `polyacc run`.

struct TyParseTables {
    // >= 0: shift target, -1: accept, <= -2: reduce (production = -code - 2); sorted by terminal
    action: &'static [&'static [(usize, i32)]],
    goto: &'static [&'static [(usize, usize)]],
    // (lhs, rhs length, action)
    prods: &'static [(usize, usize, TyActionFn)],
    term_names: &'static [&'static str],
    state_symbols: &'static [&'static str],
    state_items: &'static [&'static [(usize, usize)]],
    prod_lhs: &'static [&'static str],
    prod_rhs: &'static [&'static [&'static str]],
    // Syntax error messages of each state (see ty_syntax_error): what it expects, whether that is
    // a single category, what was just read, and +close / -close for bracket states
    err_desc: &'static [&'static str],
    err_single: &'static [bool],
    err_ctx: &'static [&'static str],
    err_bracket: &'static [i32],
    // Hand-written messages from a .messages file: (state, message), sorted by state
    err_message: &'static [(usize, &'static str)],
    // The same action and goto tables packed by row displacement, for fast lookup: row s, column c
    // is at base[s] + c if check[base[s] + c] == s
    act_base: &'static [u32],
    act_check: &'static [i32],
    act_value: &'static [i32],
    goto_base: &'static [u32],
    goto_check: &'static [i32],
    goto_value: &'static [i32],
    // GLR (empty unless #[glr]): actions besides the one in `action`, by (state, terminal), sorted;
    // #[prefer] of each production; display name of each nonterminal
    extra: &'static [((usize, usize), &'static [i32])],
    prefer: &'static [bool],
    nt_names: &'static [&'static str],
    // #[repair] (empty unless declared): for each terminal, -1 if a repair never inserts it, -2 if it
    // is inserted without a value, else the production computing its value (#[missing]); and the
    // nonterminals a repair may insert, with the production computing their value
    repair_terms: &'static [i32],
    repair_nts: &'static [(usize, usize)],
}

impl TyParseTables {
    #[inline]
    fn action(&self, state: usize, term: usize) -> Option<i32> {
        let i = self.act_base[state] as usize + term;
        if self.act_check[i] == state as i32 {
            Some(self.act_value[i])
        } else {
            None
        }
    }
    #[inline]
    fn goto(&self, state: usize, nt: usize) -> usize {
        let i = self.goto_base[state] as usize + nt;
        assert!(self.goto_check[i] == state as i32, "polyacc: missing goto");
        self.goto_value[i] as usize
    }
}

struct TyFrame {
    state: usize,
    value: Value,
    loc: Loc,
    below: Option<Rc<TyFrame>>,
}

/// Number of tokens that must be shifted after an error before a new error is reported (as in yacc).
const TY_ERR_SHIFTS: usize = 3;

struct TyErrList {
    info: SyntaxError,
    rest: Option<Rc<TyErrList>>,
}

fn ty_errs(mut e: &Option<Rc<TyErrList>>) -> Vec<SyntaxError> {
    let mut out = Vec::new();
    while let Some(c) = e {
        out.push(c.info.clone());
        e = &c.rest;
    }
    out.reverse();
    out
}

/// One stack entry: the LR state, the grammar symbol it was entered on, its value and location.
#[derive(Clone)]
pub struct Element {
    pub state: usize,
    pub symbol: &'static str,
    pub value: Value,
    pub loc: Loc,
}

/// An LR(0) item: production number and dot position.
#[derive(Clone, Debug)]
pub struct Item {
    pub production: usize,
    pub dot: usize,
    pub lhs: &'static str,
    pub rhs: &'static [&'static str],
}

impl fmt::Display for Item {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&str> = self.rhs[..self.dot].to_vec();
        parts.push(".");
        parts.extend_from_slice(&self.rhs[self.dot..]);
        write!(f, "{} -> {}", self.lhs, parts.join(" "))
    }
}

/// Parser state. It is persistent: cloning is cheap and a saved state can be resumed at any time.
#[derive(Clone)]
pub struct Env<'a> {
    tables: &'static TyParseTables,
    top: Rc<TyFrame>,
    lookahead: Option<Token>,
    externs: &'a dyn Externs,
    err_shifts: usize,
    errors: Option<Rc<TyErrList>>,
}

impl<'a> Env<'a> {
    pub fn state(&self) -> usize {
        self.top.state
    }

    pub fn lookahead(&self) -> Option<&Token> {
        self.lookahead.as_ref()
    }

    /// Errors reported so far, in input order.
    pub fn errors(&self) -> Vec<SyntaxError> {
        ty_errs(&self.errors)
    }

    /// Names of the terminals acceptable in this state (excluding error).
    pub fn expected_tokens(&self) -> Vec<String> {
        self.tables.action[self.top.state].iter().filter(|&&(k, _)| k != 1).map(|&(k, _)| self.tables.term_names[k].to_string()).collect()
    }

    /// Whether feeding terminal `kind` next leads to at least one shift (or accept).
    pub fn acceptable(&self, kind: usize) -> bool {
        ty_feed(self.tables, self.top.clone(), kind).is_some()
    }

    /// Top of the stack, or None if the stack holds only the start state.
    pub fn top(&self) -> Option<Element> {
        let f = &self.top;
        f.below.as_ref()?;
        Some(Element { state: f.state, symbol: self.tables.state_symbols[f.state], value: f.value.clone(), loc: f.loc })
    }

    /// This state with the top stack entry removed, or None if the stack holds only the start state.
    pub fn pop(&self) -> Option<Env<'a>> {
        let below = self.top.below.clone()?;
        let mut e = self.clone();
        e.top = below;
        Some(e)
    }

    /// Stack entries from bottom to top (the start state is not included).
    pub fn stack(&self) -> Vec<Element> {
        let mut out = Vec::new();
        let mut f = self.top.clone();
        while let Some(b) = f.below.clone() {
            out.push(Element { state: f.state, symbol: self.tables.state_symbols[f.state], value: f.value.clone(), loc: f.loc });
            f = b;
        }
        out.reverse();
        out
    }

    /// Kernel LR(0) items of a state (the current state by default).
    pub fn items(&self, state: Option<usize>) -> Vec<Item> {
        let t = self.tables;
        t.state_items[state.unwrap_or(self.top.state)]
            .iter()
            .map(|&(p, dot)| Item { production: p, dot, lhs: t.prod_lhs[p], rhs: t.prod_rhs[p] })
            .collect()
    }

    /// A production as a completed item (the dot at the end), e.g. that of AboutToReduce.
    pub fn production(&self, p: usize) -> Item {
        let t = self.tables;
        Item { production: p, dot: t.prod_rhs[p].len(), lhs: t.prod_lhs[p], rhs: t.prod_rhs[p] }
    }
}

/// An error was detected. `resume()` performs yacc-style recovery.
/// `error` is the error that this step reports, or None when the report is suppressed
/// (fewer than 3 tokens shifted since the previous error) or was already made by the lexer.
#[derive(Clone)]
pub struct HandlingError<'a> {
    pub env: Env<'a>,
    pub error: Option<SyntaxError>,
    // value of the error symbol to shift
    info: SyntaxError,
    // number of stack entries to drop first (the right-hand side of a failed action)
    pop: usize,
    // the lookahead is a lexer error token: consume it rather than keep it
    consume: bool,
}

/// One step of the parser.
#[derive(Clone)]
pub enum Checkpoint<'a> {
    /// The parser needs the next token (see `offer`).
    InputNeeded(Env<'a>),
    /// A token (or the error symbol) is about to be shifted.
    Shifting { before: Env<'a>, after: Env<'a> },
    /// A production is about to be reduced.
    AboutToReduce { env: Env<'a>, production: usize },
    /// An error was detected.
    HandlingError(HandlingError<'a>),
    /// The input was accepted.
    Accepted { value: Value, errors: Vec<SyntaxError> },
    /// Recovery failed. `error` is the first reported error.
    Rejected { error: SyntaxError, errors: Vec<SyntaxError> },
}

impl<'a> Checkpoint<'a> {
    /// Feed the next token (only valid on InputNeeded).
    pub fn offer(&self, tok: Token) -> Checkpoint<'a> {
        let Checkpoint::InputNeeded(env) = self else { panic!("offer: the parser does not need input") };
        let mut e = env.clone();
        if tok.kind == 1 {
            // An error token from the lexer has already been diagnosed: record it as is
            e.errors = Some(Rc::new(TyErrList { info: ty_token_error(&tok), rest: e.errors.take() }));
        }
        e.lookahead = Some(tok);
        ty_decide(e)
    }

    /// Continue (only valid on Shifting, AboutToReduce and HandlingError).
    pub fn resume(&self) -> Checkpoint<'a> {
        match self {
            Checkpoint::Shifting { after, .. } => ty_decide(after.clone()),
            Checkpoint::AboutToReduce { env, production } => match ty_reduce(env, *production) {
                Ok(e) => ty_decide(e),
                Err(e) => {
                    let info = SyntaxError { loc: e.loc, message: e.message, expected: Rc::from(vec![]), found: String::new() };
                    let n = env.tables.prods[*production].1;
                    Checkpoint::HandlingError(HandlingError { env: env.clone(), error: Some(info.clone()), info, pop: n, consume: false })
                }
            },
            Checkpoint::HandlingError(h) => ty_recover(h),
            _ => panic!("resume: nothing to resume"),
        }
    }
}

fn ty_start<'a>(t: &'static TyParseTables, state: usize, x: &'a dyn Externs) -> Checkpoint<'a> {
    Checkpoint::InputNeeded(Env {
        tables: t,
        top: Rc::new(TyFrame { state, value: ty_unit(), loc: NO_LOC, below: None }),
        lookahead: None,
        externs: x,
        err_shifts: 0,
        errors: None,
    })
}

fn ty_token_error(tok: &Token) -> SyntaxError {
    match tok.value.downcast_ref::<SyntaxError>() {
        Some(e) => e.clone(),
        None => SyntaxError { loc: tok.loc, message: "invalid token".into(), expected: Rc::from(vec![]), found: ty_py_repr(&tok.text) },
    }
}

fn ty_decide(env: Env<'_>) -> Checkpoint<'_> {
    let Some(la) = env.lookahead.clone() else { return Checkpoint::InputNeeded(env) };
    let t = env.tables;
    let Some(code) = t.action(env.top.state, la.kind) else {
        if la.kind == 1 {
            return Checkpoint::HandlingError(HandlingError { info: ty_token_error(&la), env, error: None, pop: 0, consume: true });
        }
        let info = ty_syntax_error(&env);
        if env.err_shifts == 0 {
            return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, consume: false });
        }
        // Suppressed: the error symbol keeps carrying the most recently reported error
        let last = env.errors.as_ref().map(|e| e.info.clone()).unwrap_or(info);
        return Checkpoint::HandlingError(HandlingError { env, error: None, info: last, pop: 0, consume: false });
    };
    if code >= 0 {
        let (value, n): (Value, usize) =
            if la.kind == 1 { (Rc::new(ty_token_error(&la)), TY_ERR_SHIFTS) } else { (la.value.clone(), env.err_shifts.saturating_sub(1)) };
        let mut after = env.clone();
        after.top = Rc::new(TyFrame { state: code as usize, value, loc: la.loc, below: Some(env.top.clone()) });
        after.lookahead = None;
        after.err_shifts = n;
        return Checkpoint::Shifting { before: env, after };
    }
    if code == -1 {
        return Checkpoint::Accepted { value: env.top.value.clone(), errors: env.errors() };
    }
    Checkpoint::AboutToReduce { env, production: (-code - 2) as usize }
}

fn ty_only_reduction(row: &[(usize, i32)]) -> Option<usize> {
    let mut prod: Option<usize> = None;
    for &(_, code) in row {
        if code > -2 {
            return None;
        }
        let p = (-code - 2) as usize;
        if prod.is_some_and(|q| q != p) {
            return None;
        }
        prod = Some(p);
    }
    prod
}

/// yacc-style recovery: pop to a state that can shift error, then shift it.
/// See the Python runtime for the exact rules; all languages must behave identically.
fn ty_recover<'a>(h: &HandlingError<'a>) -> Checkpoint<'a> {
    let e = &h.env;
    let t = e.tables;
    let mut errors = e.errors.clone();
    if let Some(err) = &h.error {
        errors = Some(Rc::new(TyErrList { info: err.clone(), rest: errors }));
    }
    let mut span: Option<(Pos, Pos)> = None;
    let mut cover = |l: Loc| {
        span = Some(match span {
            None => (l.start, l.end),
            Some((lo, hi)) => {
                (if l.start.offset < lo.offset { l.start } else { lo }, if l.end.offset > hi.offset { l.end } else { hi })
            }
        });
    };
    let reject = |errors: &Option<Rc<TyErrList>>| {
        let errs = ty_errs(errors);
        let first = errs.first().cloned().unwrap_or_else(|| h.info.clone());
        Checkpoint::Rejected { error: first, errors: errs }
    };
    let mut top = e.top.clone();
    for _ in 0..h.pop {
        cover(top.loc);
        top = top.below.clone().unwrap();
    }
    let mut la = e.lookahead.clone();
    if let Some(tok) = &e.lookahead {
        cover(tok.loc);
        if h.consume {
            la = None;
        } else if e.err_shifts == TY_ERR_SHIFTS {
            // Recovery just happened and this token still does not fit: discard it
            if tok.kind == 0 {
                return reject(&errors);
            }
            la = None;
        }
    }
    let mut popped = false;
    let code = loop {
        let row = t.action[top.state];
        if let Some(c) = t.action(top.state, 1) {
            if c >= 0 {
                break c as usize;
            }
        }
        let red = if popped { None } else { ty_only_reduction(row) };
        if let Some(red) = red {
            // Default reduction: the state can only reduce, so finish that phrase instead of discarding it
            let mut env = e.clone();
            env.top = top.clone();
            match ty_reduce(&env, red) {
                Ok(next) => top = next.top,
                Err(err) => {
                    let info = SyntaxError { loc: err.loc, message: err.message, expected: Rc::from(vec![]), found: String::new() };
                    errors = Some(Rc::new(TyErrList { info, rest: errors }));
                    for _ in 0..t.prods[red].1 {
                        cover(top.loc);
                        top = top.below.clone().unwrap();
                    }
                    popped = true;
                }
            }
            continue;
        }
        let Some(below) = top.below.clone() else { return reject(&errors) };
        cover(top.loc);
        top = below;
        popped = true;
    };
    let (lo, hi) = span.unwrap_or((top.loc.end, top.loc.end));
    let mut after = e.clone();
    after.top = Rc::new(TyFrame { state: code, value: Rc::new(h.info.clone()), loc: Loc { start: lo, end: hi }, below: Some(top) });
    after.lookahead = la;
    after.err_shifts = TY_ERR_SHIFTS;
    after.errors = errors;
    Checkpoint::Shifting { before: e.clone(), after }
}

fn ty_reduce<'a>(env: &Env<'a>, prod: usize) -> TyResult<Env<'a>> {
    let t = env.tables;
    let (lhs, n, fun) = t.prods[prod];
    let mut vals: Vec<Value> = Vec::with_capacity(n);
    let mut locs: Vec<Loc> = Vec::with_capacity(n);
    let mut f = env.top.clone();
    for _ in 0..n {
        vals.push(f.value.clone());
        locs.push(f.loc);
        f = f.below.clone().unwrap();
    }
    vals.reverse();
    locs.reverse();
    let loc = if n > 0 { Loc { start: locs[0].start, end: locs[n - 1].end } } else { Loc { start: f.loc.end, end: f.loc.end } };
    let value = fun(&vals, &locs, loc, env.externs)?;
    let mut e = env.clone();
    e.top = Rc::new(TyFrame { state: t.goto(f.state, lhs), value, loc, below: Some(f) });
    Ok(e)
}

/// Run the reductions terminal `kind` causes and shift it, on states only (no values).
/// None if `kind` is an error there. Accepting returns the frame unchanged.
fn ty_feed(t: &TyParseTables, mut top: Rc<TyFrame>, kind: usize) -> Option<Rc<TyFrame>> {
    loop {
        let code = t.action(top.state, kind)?;
        if code == -1 {
            return Some(top);
        }
        if code >= 0 {
            let loc = top.loc;
            return Some(Rc::new(TyFrame { state: code as usize, value: ty_unit(), loc, below: Some(top) }));
        }
        let (lhs, n, _) = t.prods[(-code - 2) as usize];
        let mut f = top.clone();
        for _ in 0..n {
            f = f.below.clone().unwrap();
        }
        top = Rc::new(TyFrame { state: t.goto(f.state, lhs), value: ty_unit(), loc: f.loc, below: Some(f.clone()) });
    }
}

fn ty_err_message(t: &TyParseTables, s: usize) -> Option<&'static str> {
    t.err_message.binary_search_by_key(&s, |&(k, _)| k).ok().map(|i| t.err_message[i].1)
}

fn ty_syntax_error(env: &Env<'_>) -> SyntaxError {
    let la = env.lookahead.as_ref().unwrap();
    let t = env.tables;
    let s = env.top.state;
    let found = if la.kind == 0 { "end of input".to_string() } else { t.term_names[la.kind].to_string() };
    let expected = env.expected_tokens();
    if let Some(m) = ty_err_message(t, s) {
        return SyntaxError { loc: la.loc, message: m.to_string(), expected: Rc::from(expected), found };
    }
    // Tokens whose insertion would let the parser take the lookahead
    let fits: Vec<usize> = t.action[s]
        .iter()
        .map(|&(k, _)| k)
        .filter(|&k| k > 1 && ty_feed(t, env.top.clone(), k).and_then(|f| ty_feed(t, f, la.kind)).is_some())
        .collect();
    let mut msg = String::new();
    if !t.err_single[s] && fits.len() == 1 {
        let place = if la.kind == 0 { "at end of input".to_string() } else { format!("before {}", found) };
        msg = format!("expected {} {}", t.term_names[fits[0]], place);
    }
    if msg.is_empty() {
        msg = if !t.err_desc[s].is_empty() {
            format!("expected {}{}, found {}", t.err_desc[s], t.err_ctx[s], found)
        } else {
            format!("unexpected {}{}", found, t.err_ctx[s])
        };
    }
    // The innermost unclosed bracket, if inserting its closing bracket would fix the error
    let mut pending: Vec<i32> = Vec::new();
    let mut fr = env.top.clone();
    while let Some(below) = fr.below.clone() {
        let b = t.err_bracket[fr.state];
        if b < 0 {
            pending.push(-b);
        } else if b > 0 {
            if let Some(c) = pending.pop() {
                if c != b {
                    break;
                }
            } else {
                if fits.contains(&(b as usize)) {
                    let p = fr.loc.start;
                    msg.push_str(&format!("; {} at {}:{} has no matching {}", t.state_symbols[fr.state], p.line, p.col, t.term_names[b as usize]));
                }
                break;
            }
        }
        fr = below;
    }
    SyntaxError { loc: la.loc, message: msg, expected: Rc::from(expected), found }
}

/// Where the fast loop stopped
enum TyFastEnd<'a> {
    Accepted(Value),
    /// At the first error: the checkpoint the checkpoint API would have reached there, and a lexer
    /// error token still to be offered to it (then the checkpoint is InputNeeded)
    Stopped(Checkpoint<'a>, Option<Token>),
}

/// The parsing loop without checkpoints: plain vectors for the stack, no intermediate states.
fn ty_fast<'a>(t: &'static TyParseTables, state: usize, it: &mut dyn Iterator<Item = Token>, last: &mut Option<Token>, x: &'a dyn Externs) -> TyFastEnd<'a> {
    let mut states: Vec<usize> = vec![state];
    let mut values: Vec<Value> = vec![ty_unit()];
    let mut locs: Vec<Loc> = vec![NO_LOC];
    let mut state = state;
    loop {
        let tok = it.next().or_else(|| last.clone()).expect("polyacc: token sequence must end with EOF");
        if tok.kind == 0 {
            *last = Some(tok.clone());
        }
        if tok.kind == 1 {
            return TyFastEnd::Stopped(Checkpoint::InputNeeded(ty_env_of(t, &states, &values, &locs, None, x)), Some(tok));
        }
        loop {
            let Some(code) = t.action(state, tok.kind) else {
                return TyFastEnd::Stopped(ty_decide(ty_env_of(t, &states, &values, &locs, Some(tok), x)), None);
            };
            if code >= 0 {
                state = code as usize;
                states.push(state);
                values.push(tok.value.clone());
                locs.push(tok.loc);
                break;
            }
            if code == -1 {
                return TyFastEnd::Accepted(values.pop().unwrap());
            }
            let prod = (-code - 2) as usize;
            let (lhs, n, fun) = t.prods[prod];
            let base = values.len() - n;
            let loc = if n > 0 { Loc { start: locs[base].start, end: locs[base + n - 1].end } } else { Loc { start: locs[base - 1].end, end: locs[base - 1].end } };
            match fun(&values[base..], &locs[base..], loc, x) {
                Ok(value) => {
                    states.truncate(base);
                    values.truncate(base);
                    locs.truncate(base);
                    state = t.goto(states[base - 1], lhs);
                    states.push(state);
                    values.push(value);
                    locs.push(loc);
                }
                Err(e) => {
                    let info = SyntaxError { loc: e.loc, message: e.message, expected: Rc::from(vec![]), found: String::new() };
                    let env = ty_env_of(t, &states, &values, &locs, Some(tok), x);
                    return TyFastEnd::Stopped(Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: n, consume: false }), None);
                }
            }
        }
    }
}

/// The persistent Env of a stack held in vectors
fn ty_env_of<'a>(t: &'static TyParseTables, states: &[usize], values: &[Value], locs: &[Loc], la: Option<Token>, x: &'a dyn Externs) -> Env<'a> {
    let mut top: Option<Rc<TyFrame>> = None;
    for i in 0..states.len() {
        top = Some(Rc::new(TyFrame { state: states[i], value: values[i].clone(), loc: locs[i], below: top }));
    }
    Env { tables: t, top: top.unwrap(), lookahead: la, externs: x, err_shifts: 0, errors: None }
}

/// Parse without recovery: stop at the first error.
fn ty_run(t: &'static TyParseTables, state: usize, tokens: Vec<Token>, x: &dyn Externs) -> Result<Value, SyntaxError> {
    let mut it = tokens.into_iter();
    let mut last: Option<Token> = None;
    match ty_fast(t, state, &mut it, &mut last, x) {
        TyFastEnd::Accepted(v) => Ok(v),
        TyFastEnd::Stopped(_, Some(tok)) => Err(ty_token_error(&tok)),
        TyFastEnd::Stopped(Checkpoint::HandlingError(h), None) => Err(h.error.clone().unwrap_or_else(|| h.info.clone())),
        TyFastEnd::Stopped(..) => unreachable!(),
    }
}

/// Parse with error recovery.
fn ty_run_recover(t: &'static TyParseTables, state: usize, tokens: Vec<Token>, x: &dyn Externs) -> (Option<Value>, Vec<SyntaxError>, bool) {
    let mut it = tokens.into_iter();
    let mut last: Option<Token> = None;
    let mut cp = match ty_fast(t, state, &mut it, &mut last, x) {
        TyFastEnd::Accepted(v) => return (Some(v), vec![], true),
        TyFastEnd::Stopped(cp, Some(tok)) => cp.offer(tok),
        TyFastEnd::Stopped(cp, None) => cp,
    };
    let mut next = move || {
        let tok = it.next().or_else(|| last.clone()).expect("polyacc: token sequence must end with EOF");
        last = Some(tok.clone());
        tok
    };
    // Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
    let mut pending: std::collections::VecDeque<TyInsert> = Default::default();
    let mut buf: std::collections::VecDeque<Token> = Default::default();
    loop {
        cp = match &cp {
            Checkpoint::InputNeeded(env) => match pending.pop_front() {
                Some(TyInsert { nt: Some(nt), tok }) => {
                    let mut e = env.clone();
                    e.top = Rc::new(TyFrame { state: t.goto(e.top.state, nt), value: tok.value, loc: tok.loc, below: Some(env.top.clone()) });
                    Checkpoint::InputNeeded(e)
                }
                Some(TyInsert { nt: None, tok }) => cp.offer(tok),
                None => {
                    let tok = match buf.pop_front() {
                        Some(tok) => tok,
                        None => next(),
                    };
                    cp.offer(tok)
                }
            },
            Checkpoint::HandlingError(h) if !t.repair_terms.is_empty() && h.pop == 0 && !h.consume && pending.is_empty() => {
                match ty_try_repair(h, &mut pending, &mut buf, &mut next) {
                    Some(r) => r,
                    None => cp.resume(),
                }
            }
            Checkpoint::Accepted { value, errors } => return (Some(value.clone()), errors.clone(), true),
            Checkpoint::Rejected { errors, .. } => return (None, errors.clone(), false),
            _ => cp.resume(),
        }
    }
}

// ---------------- Repairs (#[repair]) ----------------
//
// The same search as the Python runtime: costs 1 to TY_REPAIR_COST, deletions from 0 up, insertions
// depth-first (nonterminals with #[missing] first, then terminals), checked on the next
// TY_REPAIR_CHECK tokens, within a budget of TY_REPAIR_BUDGET simulated steps.

const TY_REPAIR_COST: usize = 3;
const TY_REPAIR_CHECK: usize = 3;
const TY_REPAIR_BUDGET: i64 = 4000;

/// A symbol a repair inserts: a terminal (nt = None) or a nonterminal with its value (in tok).
struct TyInsert {
    nt: Option<usize>,
    tok: Token,
}

/// A stack of states only, for the search
struct TyRFrame {
    state: usize,
    below: Option<Rc<TyRFrame>>,
}

/// Feed a terminal on states only: 0 after a shift, 1 on accept, 2 on an error.
fn ty_repair_step(t: &TyParseTables, mut top: Rc<TyRFrame>, kind: usize) -> (u8, Rc<TyRFrame>) {
    loop {
        let code = match t.action(top.state, kind) {
            None => return (2, top),
            Some(c) => c,
        };
        if code == -1 {
            return (1, top);
        }
        if code >= 0 {
            return (0, Rc::new(TyRFrame { state: code as usize, below: Some(top) }));
        }
        let (lhs, n, _) = t.prods[(-code - 2) as usize];
        let mut f = top.clone();
        for _ in 0..n {
            f = f.below.clone().unwrap();
        }
        top = Rc::new(TyRFrame { state: t.goto(f.state, lhs), below: Some(f) });
    }
}

fn ty_goto_opt(t: &TyParseTables, state: usize, nt: usize) -> Option<usize> {
    let row = t.goto[state];
    row.binary_search_by_key(&nt, |&(k, _)| k).ok().map(|i| row[i].1)
}

struct TyRepairSearch<'t> {
    t: &'t TyParseTables,
    toks: &'t [Token],
    cands: Vec<i64>,
    budget: i64,
}

impl TyRepairSearch<'_> {
    fn check(&mut self, mut fr: Rc<TyRFrame>, d: usize) -> bool {
        let end = (d + TY_REPAIR_CHECK).min(self.toks.len());
        for i in d..end {
            self.budget -= 1;
            let (st, nf) = ty_repair_step(self.t, fr, self.toks[i].kind);
            fr = nf;
            if st == 2 {
                return false;
            }
            if st == 1 {
                return true;
            }
        }
        true
    }

    fn dfs(&mut self, fr: Rc<TyRFrame>, n: usize, seq: &mut Vec<i64>, d: usize) -> bool {
        if n == 0 {
            return self.check(fr, d);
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
                match ty_goto_opt(self.t, fr.state, (-c - 1) as usize) {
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

/// The number of tokens deleted and the symbols inserted (a terminal k as k, a nonterminal n as -n - 1).
fn ty_repair_search(t: &TyParseTables, top: Rc<TyRFrame>, toks: &[Token]) -> Option<(usize, Vec<i64>)> {
    let mut cands: Vec<i64> = t.repair_nts.iter().map(|&(n, _)| -(n as i64) - 1).collect();
    cands.extend((2..t.repair_terms.len()).filter(|&k| t.repair_terms[k] != -1).map(|k| k as i64));
    let mut s = TyRepairSearch { t, toks, cands, budget: TY_REPAIR_BUDGET };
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

/// Repair the error of h if possible (see _try_repair in the Python runtime).
fn ty_try_repair<'a>(
    h: &HandlingError<'a>,
    pending: &mut std::collections::VecDeque<TyInsert>,
    buf: &mut std::collections::VecDeque<Token>,
    next: &mut dyn FnMut() -> Token,
) -> Option<Checkpoint<'a>> {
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
    // The stack's states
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
    let (d, seq) = ty_repair_search(t, top.unwrap(), &toks)?;
    let at = toks[d].loc.start;
    let loc = Loc { start: at, end: at };
    let mut inserted = Vec::new();
    for &c in &seq {
        if c >= 0 {
            let code = t.repair_terms[c as usize];
            let value = if code == -2 { ty_unit() } else { (t.prods[code as usize].2)(&[], &[], loc, e.externs).ok()? };
            inserted.push(TyInsert { nt: None, tok: Token { kind: c as usize, value, loc, text: String::new() } });
        } else {
            let nt = (-c - 1) as usize;
            let p = t.repair_nts.iter().find(|x| x.0 == nt).unwrap().1;
            let value = (t.prods[p].2)(&[], &[], loc, e.externs).ok()?;
            inserted.push(TyInsert { nt: Some(nt), tok: Token { kind: 0, value, loc, text: String::new() } });
        }
    }
    let names: Vec<&str> = seq.iter().map(|&c| if c >= 0 { t.term_names[c as usize] } else { t.nt_names[(-c - 1) as usize] }).collect();
    let deleted: Vec<&str> = toks[..d].iter().map(|tok| if tok.kind == 0 { "end of input" } else { t.term_names[tok.kind] }).collect();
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
    Some(Checkpoint::InputNeeded(c))
}

// ---------------- GLR ----------------
//
// A graph-structured stack; reductions are recorded as derivations and evaluated after the parse,
// once ambiguities are resolved. See the Python runtime: every language runs the same algorithm.
// Nodes, edges and derivations live in vectors and refer to each other by index.

struct TyGNode {
    state: usize,
    end: Pos,
    edges: Vec<usize>,
}

#[derive(PartialEq)]
struct TyGDeriv {
    prod: usize,
    kids: Vec<usize>,
    end: Pos,
}

struct TyGEdge {
    to: usize,
    leaf: Option<Token>,
    derivs: Vec<TyGDeriv>,
    /// Number of #[prefer] productions in the best reading (-1: not computed yet)
    score: i64,
    value: Option<(Value, Loc)>,
}

struct TyGss {
    nodes: Vec<TyGNode>,
    edges: Vec<TyGEdge>,
}

fn ty_glr_actions(t: &TyParseTables, state: usize, kind: usize) -> Vec<i32> {
    let Some(code) = t.action(state, kind) else { return vec![] };
    let mut out = vec![code];
    if let Ok(i) = t.extra.binary_search_by_key(&(state, kind), |&(k, _)| k) {
        out.extend_from_slice(t.extra[i].1);
    }
    out
}

/// Every path of `k` edges down from node `n` (in edge order): the node it ends at and its edges left to right.
/// With `via`, only the paths through that edge.
fn ty_glr_paths(g: &TyGss, n: usize, k: usize, via: Option<usize>) -> Vec<(usize, Vec<usize>)> {
    fn walk(g: &TyGss, node: usize, k: usize, used: bool, via: Option<usize>, kids: &mut Vec<usize>, out: &mut Vec<(usize, Vec<usize>)>) {
        if k == 0 {
            if via.is_none() || used {
                out.push((node, kids.iter().rev().copied().collect()));
            }
            return;
        }
        for &e in &g.nodes[node].edges {
            kids.push(e);
            walk(g, g.edges[e].to, k - 1, used || Some(e) == via, via, kids, out);
            kids.pop();
        }
    }
    let mut out = Vec::new();
    walk(g, n, k, false, via, &mut Vec::new(), &mut out);
    out
}

fn ty_glr_parse(t: &TyParseTables, state: usize, tokens: Vec<Token>, x: &dyn Externs) -> Result<Value, SyntaxError> {
    let mut g = TyGss { nodes: vec![TyGNode { state, end: NO_LOC.end, edges: vec![] }], edges: vec![] };
    let mut frontier: Vec<usize> = vec![0];
    let mut end = NO_LOC.end;
    let mut it = tokens.into_iter();
    loop {
        let tok = it.next().expect("polyacc: token sequence must end with EOF");
        let kind = tok.kind;
        if kind == 1 {
            return Err(ty_token_error(&tok));
        }
        let mut queue: Vec<(usize, usize, Option<usize>)> = Vec::new();
        for &n in &frontier {
            for code in ty_glr_actions(t, g.nodes[n].state, kind) {
                if code <= -2 {
                    queue.push((n, (-code - 2) as usize, None));
                }
            }
        }
        let mut qi = 0;
        while qi < queue.len() {
            let (n, p, via) = queue[qi];
            qi += 1;
            let (lhs, size, _) = t.prods[p];
            for (pred, kids) in ty_glr_paths(&g, n, size, via) {
                let s2 = t.goto(g.nodes[pred].state, lhs);
                let d = TyGDeriv { prod: p, kids, end: g.nodes[pred].end };
                let Some(m) = frontier.iter().copied().find(|&x| g.nodes[x].state == s2) else {
                    g.edges.push(TyGEdge { to: pred, leaf: None, derivs: vec![d], score: -1, value: None });
                    g.nodes.push(TyGNode { state: s2, end, edges: vec![g.edges.len() - 1] });
                    let m = g.nodes.len() - 1;
                    frontier.push(m);
                    for code in ty_glr_actions(t, s2, kind) {
                        if code <= -2 {
                            queue.push((m, (-code - 2) as usize, None));
                        }
                    }
                    continue;
                };
                if let Some(old) = g.nodes[m].edges.iter().copied().find(|&e| g.edges[e].to == pred) {
                    // Another reading of the same symbol over the same input
                    if !g.edges[old].derivs.contains(&d) {
                        g.edges[old].derivs.push(d);
                    }
                    continue;
                }
                g.edges.push(TyGEdge { to: pred, leaf: None, derivs: vec![d], score: -1, value: None });
                let e = g.edges.len() - 1;
                g.nodes[m].edges.push(e);
                // Paths through the new edge may allow reductions already done elsewhere
                for &xn in &frontier {
                    for code in ty_glr_actions(t, g.nodes[xn].state, kind) {
                        if code <= -2 && t.prods[(-code - 2) as usize].1 > 0 {
                            queue.push((xn, (-code - 2) as usize, Some(e)));
                        }
                    }
                }
            }
        }
        if kind == 0 {
            for &n in &frontier {
                if ty_glr_actions(t, g.nodes[n].state, 0).contains(&-1) {
                    let root = g.nodes[n].edges[0];
                    return ty_glr_eval(t, &mut g, root, x);
                }
            }
        }
        let mut next: Vec<usize> = Vec::new();
        for &n in &frontier {
            for code in ty_glr_actions(t, g.nodes[n].state, kind) {
                if code >= 0 {
                    let m = match next.iter().copied().find(|&x| g.nodes[x].state == code as usize) {
                        Some(m) => m,
                        None => {
                            g.nodes.push(TyGNode { state: code as usize, end: tok.loc.end, edges: vec![] });
                            next.push(g.nodes.len() - 1);
                            g.nodes.len() - 1
                        }
                    };
                    g.edges.push(TyGEdge { to: n, leaf: Some(tok.clone()), derivs: vec![], score: -1, value: None });
                    let e = g.edges.len() - 1;
                    g.nodes[m].edges.push(e);
                }
            }
        }
        if next.is_empty() {
            return Err(ty_glr_syntax_error(t, &g, &frontier, &tok));
        }
        frontier = next;
        end = tok.loc.end;
    }
}

fn ty_glr_syntax_error(t: &TyParseTables, g: &TyGss, frontier: &[usize], tok: &Token) -> SyntaxError {
    let kind = tok.kind;
    let mut dead: Vec<usize> = frontier.iter().copied().filter(|&n| ty_glr_actions(t, g.nodes[n].state, kind).is_empty()).collect();
    if dead.is_empty() {
        dead = frontier.to_vec();
    }
    let s = g.nodes[dead[0]].state;
    let found = if kind == 0 { "end of input".to_string() } else { t.term_names[kind].to_string() };
    let mut kinds: Vec<usize> = dead.iter().flat_map(|&n| t.action[g.nodes[n].state].iter().map(|&(k, _)| k)).filter(|&k| k != 1).collect();
    kinds.sort();
    kinds.dedup();
    let expected: Vec<String> = kinds.iter().map(|&k| t.term_names[k].to_string()).collect();
    let msg = if let Some(m) = ty_err_message(t, s) {
        m.to_string()
    } else if !t.err_desc[s].is_empty() {
        format!("expected {}{}, found {}", t.err_desc[s], t.err_ctx[s], found)
    } else {
        format!("unexpected {}{}", found, t.err_ctx[s])
    };
    SyntaxError { loc: tok.loc, message: msg, expected: Rc::from(expected), found }
}

fn ty_glr_span_end(g: &TyGss, mut e: usize, last: bool) -> Pos {
    loop {
        if let Some(tok) = &g.edges[e].leaf {
            return if last { tok.loc.end } else { tok.loc.start };
        }
        let d = &g.edges[e].derivs[0];
        if d.kids.is_empty() {
            return d.end;
        }
        e = if last { d.kids[d.kids.len() - 1] } else { d.kids[0] };
    }
}

/// Score every edge below `root`: the most #[prefer] productions any of its readings contains.
fn ty_glr_scores(t: &TyParseTables, g: &mut TyGss, root: usize) {
    let mut stack = vec![(root, false)];
    while let Some((e, ready)) = stack.pop() {
        if g.edges[e].score >= 0 {
            continue;
        }
        if g.edges[e].leaf.is_some() {
            g.edges[e].score = 0;
            continue;
        }
        if !ready {
            stack.push((e, true));
            for d in &g.edges[e].derivs {
                for &k in &d.kids {
                    if g.edges[k].score < 0 {
                        stack.push((k, false));
                    }
                }
            }
            continue;
        }
        let best = g.edges[e].derivs.iter().map(|d| ty_glr_deriv_score(t, g, d)).max().unwrap();
        g.edges[e].score = best;
    }
}

fn ty_glr_deriv_score(t: &TyParseTables, g: &TyGss, d: &TyGDeriv) -> i64 {
    (if t.prefer[d.prod] { 1 } else { 0 }) + d.kids.iter().map(|&k| g.edges[k].score).sum::<i64>()
}

fn ty_glr_choose(t: &TyParseTables, g: &TyGss, e: usize) -> Result<usize, SyntaxError> {
    let ds = &g.edges[e].derivs;
    if ds.len() == 1 {
        return Ok(0);
    }
    let cands: Vec<usize> = (0..ds.len()).filter(|&i| ty_glr_deriv_score(t, g, &ds[i]) == g.edges[e].score).collect();
    if cands.len() == 1 {
        return Ok(cands[0]);
    }
    let name = t.nt_names[t.prods[ds[0].prod].0];
    let loc = Loc { start: ty_glr_span_end(g, e, false), end: ty_glr_span_end(g, e, true) };
    Err(SyntaxError { loc, message: format!("ambiguous input: {} ways to read this as {}", cands.len(), name), expected: Rc::from(vec![]), found: String::new() })
}

fn ty_glr_eval(t: &TyParseTables, g: &mut TyGss, root: usize, x: &dyn Externs) -> Result<Value, SyntaxError> {
    ty_glr_scores(t, g, root);
    let mut stack = vec![root];
    while let Some(&e) = stack.last() {
        if g.edges[e].value.is_some() {
            stack.pop();
            continue;
        }
        if let Some(tok) = &g.edges[e].leaf {
            g.edges[e].value = Some((tok.value.clone(), tok.loc));
            stack.pop();
            continue;
        }
        let di = ty_glr_choose(t, g, e)?;
        let d = &g.edges[e].derivs[di];
        let pending: Vec<usize> = d.kids.iter().rev().copied().filter(|&k| g.edges[k].value.is_none()).collect();
        if !pending.is_empty() {
            stack.extend(pending);
            continue;
        }
        let vals: Vec<Value> = d.kids.iter().map(|&k| g.edges[k].value.as_ref().unwrap().0.clone()).collect();
        let locs: Vec<Loc> = d.kids.iter().map(|&k| g.edges[k].value.as_ref().unwrap().1).collect();
        let loc = if locs.is_empty() { Loc { start: d.end, end: d.end } } else { Loc { start: locs[0].start, end: locs[locs.len() - 1].end } };
        let fun = t.prods[d.prod].2;
        match fun(&vals, &locs, loc, x) {
            Ok(v) => g.edges[e].value = Some((v, loc)),
            Err(err) => return Err(SyntaxError { loc: err.loc, message: err.message, expected: Rc::from(vec![]), found: String::new() }),
        }
        stack.pop();
    }
    Ok(g.edges[root].value.take().unwrap().0)
}

/// Parse with the GLR parser: stop at the first error or unresolved ambiguity.
fn ty_glr_run(t: &'static TyParseTables, state: usize, tokens: Vec<Token>, x: &dyn Externs) -> Result<Value, SyntaxError> {
    ty_glr_parse(t, state, tokens, x)
}

/// The GLR parser does not recover from errors: the result holds the first error.
fn ty_glr_run_recover(t: &'static TyParseTables, state: usize, tokens: Vec<Token>, x: &dyn Externs) -> (Option<Value>, Vec<SyntaxError>, bool) {
    match ty_glr_parse(t, state, tokens, x) {
        Ok(v) => (Some(v), vec![], true),
        Err(e) => (None, vec![e], false),
    }
}

// ---------------- Actions for EBNF expansions ----------------

/// A list under construction: reversed linked list
struct TyBuilder {
    head: Value,
    tail: Option<Rc<TyBuilder>>,
}

fn ty_m_unit(_v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    Ok(ty_unit())
}

fn ty_m_first(v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    Ok(v[0].clone())
}

fn ty_m_none<T: 'static>(_v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    Ok(Rc::new(None::<T>))
}

fn ty_m_some<T: Clone + 'static>(v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    Ok(Rc::new(Some(ty_get::<T>(&v[0]))))
}

fn ty_m_empty<T: 'static>(_v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    let l: List<T> = Rc::from(Vec::new());
    Ok(Rc::new(l))
}

fn ty_m_nil(_v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    Ok(Rc::new(None::<Rc<TyBuilder>>))
}

fn ty_m_single(v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    Ok(Rc::new(Some(Rc::new(TyBuilder { head: v[0].clone(), tail: None }))))
}

fn ty_m_cons<const LI: usize, const EI: usize>(v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    let tail = ty_get::<Option<Rc<TyBuilder>>>(&v[LI]);
    Ok(Rc::new(Some(Rc::new(TyBuilder { head: v[EI].clone(), tail }))))
}

fn ty_m_freeze<T: Clone + 'static>(v: &[Value], _l: &[Loc], _loc: Loc, _x: &dyn Externs) -> TyResult<Value> {
    let mut items: Vec<T> = Vec::new();
    let mut b = ty_get::<Option<Rc<TyBuilder>>>(&v[0]);
    while let Some(c) = b {
        items.push(ty_get::<T>(&c.head));
        b = c.tail.clone();
    }
    items.reverse();
    let l: List<T> = Rc::from(items);
    Ok(Rc::new(l))
}

// ---------------- Persistent maps ----------------

/// A persistent map (`Map<K, V>` in the spec): `set` and `remove` return a new map and leave this
/// one unchanged. The versions of a map share one `HashMap`: the newest holds it, and each older
/// one holds the change that turns it back into that version. Using an older version moves the
/// `HashMap` back to it ("rerooting"), so the usual use, where only the newest version is used,
/// costs a `HashMap` operation.
pub struct Map<K, V>(Rc<std::cell::RefCell<TyMapNode<K, V>>>);

enum TyMapNode<K, V> {
    Root(std::collections::HashMap<K, V>),
    /// This version is the next one with the key bound to the value (or absent: `None`)
    Diff(K, Option<V>, Map<K, V>),
}

impl<K, V> Clone for Map<K, V> {
    fn clone(&self) -> Self {
        Map(self.0.clone())
    }
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> Default for Map<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> Map<K, V> {
    /// The empty map.
    pub fn new() -> Self {
        Map(Rc::new(std::cell::RefCell::new(TyMapNode::Root(std::collections::HashMap::new()))))
    }

    fn take(&self) -> TyMapNode<K, V> {
        std::mem::replace(&mut *self.0.borrow_mut(), TyMapNode::Root(std::collections::HashMap::new()))
    }

    /// Make this version the one that holds the data.
    fn reroot(&self) {
        let mut path = Vec::new();
        let mut n = self.clone();
        loop {
            let next = match &*n.0.borrow() {
                TyMapNode::Root(_) => None,
                TyMapNode::Diff(_, _, next) => Some(next.clone()),
            };
            match next {
                None => break,
                Some(next) => {
                    path.push(n);
                    n = next;
                }
            }
        }
        for v in path.into_iter().rev() {
            let TyMapNode::Diff(k, old, next) = v.take() else { unreachable!() };
            let TyMapNode::Root(mut d) = next.take() else { unreachable!() };
            let cur = match old {
                Some(o) => d.insert(k.clone(), o),
                None => d.remove(&k),
            };
            *next.0.borrow_mut() = TyMapNode::Diff(k, cur, v.clone());
            *v.0.borrow_mut() = TyMapNode::Root(d);
        }
    }

    fn with_data<R>(&self, f: impl FnOnce(&std::collections::HashMap<K, V>) -> R) -> R {
        self.reroot();
        match &*self.0.borrow() {
            TyMapNode::Root(d) => f(d),
            TyMapNode::Diff(..) => unreachable!(),
        }
    }

    /// The value of `k`.
    pub fn get(&self, k: &K) -> Option<V> {
        self.with_data(|d| d.get(k).cloned())
    }

    fn with(&self, k: K, v: Option<V>) -> Self {
        self.reroot();
        let TyMapNode::Root(mut d) = self.take() else { unreachable!() };
        let old = match v {
            Some(v) => d.insert(k.clone(), v),
            None => d.remove(&k),
        };
        let n = Map(Rc::new(std::cell::RefCell::new(TyMapNode::Root(d))));
        *self.0.borrow_mut() = TyMapNode::Diff(k, old, n.clone());
        n
    }

    /// The map with `k` bound to `v`.
    pub fn set(&self, k: K, v: V) -> Self {
        self.with(k, Some(v))
    }

    /// The map without `k`.
    pub fn remove(&self, k: &K) -> Self {
        if self.with_data(|d| d.contains_key(k)) { self.with(k.clone(), None) } else { self.clone() }
    }

    pub fn len(&self) -> usize {
        self.with_data(|d| d.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The entries, in key order.
    pub fn entries(&self) -> Vec<(K, V)>
    where
        K: Ord,
    {
        let mut es: Vec<(K, V)> = self.with_data(|d| d.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        es.sort_by(|a, b| a.0.cmp(&b.0));
        es
    }
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone + PartialEq> PartialEq for Map<K, V> {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0) || self.with_data(|a| a.clone()) == other.with_data(|b| b.clone())
    }
}

impl<K: Clone + Eq + std::hash::Hash + Ord + std::fmt::Debug, V: Clone + std::fmt::Debug> std::fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.entries()).finish()
    }
}

impl<K: Clone + Eq + std::hash::Hash + Ord + Sexp, V: Clone + Sexp> Sexp for Map<K, V> {
    fn sexp(&self) -> String {
        let mut s = String::from("(Map");
        for (k, v) in self.entries() {
            s.push_str(&format!(" ({} {})", k.sexp(), v.sexp()));
        }
        s.push(')');
        s
    }
}

// ---------------- S-expressions (canonical form for cross-language tests) ----------------

/// Canonical S-expression (identical across target languages). Automatic location fields are omitted.
pub trait Sexp {
    fn sexp(&self) -> String;
    /// Form used at the top level: an option is shown as its value.
    fn sexp_top(&self) -> String {
        self.sexp()
    }
}

/// Convert a value to its canonical S-expression.
pub fn to_sexp<T: Sexp + ?Sized>(v: &T) -> String {
    v.sexp_top()
}

fn ty_sexp_str(s: &str) -> String {
    let mut b = String::from("\"");
    for r in s.chars() {
        match r {
            '"' => b.push_str("\\\""),
            '\\' => b.push_str("\\\\"),
            '\n' => b.push_str("\\n"),
            '\t' => b.push_str("\\t"),
            '\r' => b.push_str("\\r"),
            r if (r as u32) < 0x20 || r as u32 == 0x7f => b.push_str(&format!("\\u{{{:x}}}", r as u32)),
            r => b.push(r),
        }
    }
    b.push('"');
    b
}

/// Format a float like Python's repr.
fn ty_sexp_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let s = format!("{:e}", f);
    let (mant, exp) = s.split_once('e').unwrap();
    let mut exp: i32 = exp.parse().unwrap();
    let neg = mant.starts_with('-');
    let digits: String = mant.trim_start_matches('-').replace('.', "");
    let out = if !(-4..16).contains(&exp) {
        let mut m = digits[..1].to_string();
        if digits.len() > 1 {
            m.push('.');
            m.push_str(&digits[1..]);
        }
        let sign = if exp < 0 { '-' } else { '+' };
        exp = exp.abs();
        format!("{}e{}{:02}", m, sign, exp)
    } else if exp < 0 {
        format!("0.{}{}", "0".repeat((-exp - 1) as usize), digits)
    } else if digits.len() <= exp as usize + 1 {
        format!("{}{}.0", digits, "0".repeat(exp as usize + 1 - digits.len()))
    } else {
        format!("{}.{}", &digits[..exp as usize + 1], &digits[exp as usize + 1..])
    };
    if neg {
        format!("-{}", out)
    } else {
        out
    }
}

fn ty_sexp_node(name: &str, parts: &[String]) -> String {
    if parts.is_empty() {
        name.to_string()
    } else {
        format!("({} {})", name, parts.join(" "))
    }
}

fn ty_sexp_record(name: &str, parts: &[String]) -> String {
    if parts.is_empty() {
        format!("{{{}}}", name)
    } else {
        format!("{{{} {}}}", name, parts.join(" "))
    }
}

impl Sexp for i64 {
    fn sexp(&self) -> String {
        self.to_string()
    }
}

impl Sexp for f64 {
    fn sexp(&self) -> String {
        ty_sexp_float(*self)
    }
}

impl Sexp for bool {
    fn sexp(&self) -> String {
        if *self { "true" } else { "false" }.into()
    }
}

impl Sexp for String {
    fn sexp(&self) -> String {
        ty_sexp_str(self)
    }
}

impl Sexp for () {
    fn sexp(&self) -> String {
        "()".into()
    }
}

impl Sexp for Loc {
    fn sexp(&self) -> String {
        format!("@{}:{}-{}:{}", self.start.line, self.start.col, self.end.line, self.end.col)
    }
}

impl<T: Sexp> Sexp for Rc<[T]> {
    fn sexp(&self) -> String {
        format!("[{}]", self.iter().map(|x| x.sexp()).collect::<Vec<_>>().join(" "))
    }
}

impl<T: Sexp> Sexp for Option<T> {
    fn sexp(&self) -> String {
        match self {
            None => "None".into(),
            Some(x) => format!("(Some {})", x.sexp()),
        }
    }
    fn sexp_top(&self) -> String {
        match self {
            None => "None".into(),
            Some(x) => x.sexp(),
        }
    }
}

macro_rules! ty_sexp_tuple {
    ($($t:ident $i:tt),+) => {
        impl<$($t: Sexp),+> Sexp for ($($t,)+) {
            fn sexp(&self) -> String {
                let parts: Vec<String> = vec![$(self.$i.sexp()),+];
                format!("#({})", parts.join(" "))
            }
        }
    };
}
ty_sexp_tuple!(A 0, B 1);
ty_sexp_tuple!(A 0, B 1, C 2);
ty_sexp_tuple!(A 0, B 1, C 2, D 3);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);

impl Sexp for SyntaxError {
    fn sexp(&self) -> String {
        ty_sexp_record(
            "SyntaxError",
            &[
                format!(":loc {}", self.loc.sexp()),
                format!(":message {}", self.message.sexp()),
                format!(":expected {}", self.expected.sexp()),
                format!(":found {}", self.found.sexp()),
            ],
        )
    }
}

// ---------------------------------------------------------------------------
// end of polyacc runtime
// ---------------------------------------------------------------------------
