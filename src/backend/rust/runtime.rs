// ---------------------------------------------------------------------------
// polypact runtime (Rust). Generated code; do not edit.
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

/// One lexical, syntax, or semantic-action error.
/// `found` is the display name of the offending token ("" for action errors).
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub loc: Loc,
    pub message: String,
    pub expected: Vec<String>,
    pub found: String,
    // #if locale
    /// The message for `message_in`: its template and arguments
    #[doc(hidden)]
    pub source: String,
    // #end
}

/// An error with a message that ty_text or ty_msg made
fn ty_error(loc: Loc, message: String, expected: Vec<String>, found: String) -> SyntaxError {
    let mut e = SyntaxError {
        loc,
        message,
        expected,
        found,
        // #if locale
        source: String::new(),
        // #end
    };
    // #if locale
    e.source = std::mem::take(&mut e.message);
    e.message = ty_render(&e.source, &[]);
    // #end
    e
}

/// The message of an error as an argument of another
fn ty_said(e: &SyntaxError) -> String {
    // #if locale
    if !e.source.is_empty() {
        return e.source.clone();
    }
    // #end
    ty_text(&e.message)
}

// ---------------- Messages ----------------

/// A template with its arguments in place of `{0}`, `{1}`, ...; `{{0}` stands for the text `{0}`
fn ty_fill(template: &str, args: &[&str]) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let inner = rest.strip_prefix('{').unwrap_or(rest);
        let n = inner.bytes().take_while(u8::is_ascii_digit).count();
        if n == 0 || !inner[n..].starts_with('}') {
            out.push('{');
        } else if inner.len() < rest.len() {
            // {{0}
            out.push_str(&rest[..n + 2]);
            rest = &inner[n + 1..];
        } else {
            match inner[..n].parse::<usize>().ok().and_then(|k| args.get(k)) {
                Some(a) => out.push_str(a),
                None => {
                    out.push('{');
                    out.push_str(&inner[..n + 1]);
                }
            }
            rest = &inner[n + 1..];
        }
    }
    out.push_str(rest);
    out
}

// #if locale
// The source of a message keeps what `message_in` translates apart from the rest: `\1 t \3` is the
// message t, `\1 t \2 a \2 b \3` the template t with the arguments a and b, which are sources too. What
// is outside of them is the same in all languages. \1 to \4 themselves are written as \4 and A to D.

fn ty_render(source: &str, table: &[(&str, &str)]) -> String {
    let mut open: Vec<Vec<String>> = vec![vec![String::new()]];
    let mut rest = source;
    while let Some(i) = rest.find(|c| ('\u{1}'..='\u{4}').contains(&c)) {
        let nested = open.len() > 1;
        let parts = open.last_mut().unwrap();
        parts.last_mut().unwrap().push_str(&rest[..i]);
        let mark = rest.as_bytes()[i];
        rest = &rest[i + 1..];
        match mark {
            1 => open.push(vec![String::new()]),
            2 => parts.push(String::new()),
            3 if nested => {
                let parts = open.pop().unwrap();
                let t = table.binary_search_by(|e| e.0.cmp(&parts[0])).map_or(parts[0].as_str(), |i| table[i].1);
                let args: Vec<&str> = parts[1..].iter().map(|x| x.as_str()).collect();
                let text = if args.is_empty() { t.to_string() } else { ty_fill(t, &args) };
                open.last_mut().unwrap().last_mut().unwrap().push_str(&text);
            }
            _ => {
                if let Some(&b) = rest.as_bytes().first() {
                    parts.last_mut().unwrap().push((b & 7) as char);
                    rest = &rest[1..];
                }
            }
        }
    }
    let mut out = open.swap_remove(0).swap_remove(0);
    out.push_str(rest);
    out
}
// #end

/// Text that is not translated, as an argument of ty_msg
fn ty_quote(s: &str) -> String {
    // #if locale
    if s.bytes().any(|b| (1..=4).contains(&b)) {
        return s.chars().fold(String::new(), |mut out, c| {
            if ('\u{1}'..='\u{4}').contains(&c) {
                out.push('\u{4}');
                out.push((c as u8 + 0x40) as char);
            } else {
                out.push(c);
            }
            out
        });
    }
    // #end
    s.to_string()
}

/// A message or a name without arguments
fn ty_text(s: &str) -> String {
    // #if locale
    return format!("\u{1}{}\u{3}", ty_quote(s));
    // #end
    s.to_string()
}

/// A message: a template and its arguments, from ty_msg, ty_text and ty_quote
fn ty_msg(template: &str, args: &[&str]) -> String {
    // #if locale
    return format!("\u{1}{}\u{2}{}\u{3}", template, args.join("\u{2}"));
    // #end
    ty_fill(template, args)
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
    // #if locale
    /// As in `SyntaxError`
    #[doc(hidden)]
    pub source: String,
    // #end
}

/// A report with the message and location of `e`
fn ty_report<D>(level: Level, diagnostic: Option<D>, e: ActionError) -> Report<D> {
    Report {
        level,
        diagnostic,
        message: e.message,
        loc: e.loc,
        // #if locale
        source: e.source,
        // #end
    }
}

impl<D> Report<D> {
    /// The report with something else as its diagnostic
    fn ty_map<E>(self, f: impl FnOnce(D) -> Option<E>) -> Report<E> {
        Report {
            level: self.level,
            diagnostic: self.diagnostic.and_then(f),
            message: self.message,
            loc: self.loc,
            // #if locale
            source: self.source,
            // #end
        }
    }
}

/// What a parse gives: the value and what is wrong with the input. A parser goes on after an error to
/// find the others, so `errors` has all it found, in input order. There is a value beside them only
/// if the grammar says how to go on with one (`error` rules, `#[repair]`). `diagnostics` holds what
/// the start rule's `#[check]` function reported, in the order it reported them.
#[derive(Clone, Debug)]
pub struct Parsed<T, D = ()> {
    pub value: Option<T>,
    pub errors: Vec<SyntaxError>,
    pub diagnostics: Vec<Report<D>>,
    //@if kept
    /// What the skips with names matched, such as comments: up to where the parser stopped. Empty if
    /// the tokens come from elsewhere.
    pub skipped: SkippedList,
    //@end
}

impl<T, D> Parsed<T, D> {
    //@if kept
    /// What was skipped right before `loc`, the location of a token or phrase: since the token before it.
    pub fn skipped_before(&self, loc: Loc) -> &[SkippedText] {
        self.skipped.before(loc)
    }

    /// What was skipped right after `loc`, the location of a token or phrase: up to the next token.
    pub fn skipped_after(&self, loc: Loc) -> &[SkippedText] {
        self.skipped.after(loc)
    }

    //@end
    /// Whether there are neither syntax errors nor error-level reports. There is a value then.
    pub fn ok(&self) -> bool {
        self.errors.is_empty() && self.diagnostics.iter().all(|r| r.level != Level::Error)
    }
}

impl<T, D: TyInfo> Parsed<T, D> {
    /// The value if all is `ok`, else what is wrong. Warnings beside a value are dropped: take them
    /// from `diagnostics` first.
    pub fn into_result(self) -> Result<T, ParseError> {
        if !self.ok() {
            let diagnostics = self.diagnostics.into_iter().map(|r| r.ty_map(|d| d.ty_info()));
            return Err(ParseError { errors: self.errors, diagnostics: diagnostics.collect() });
        }
        Ok(self.value.expect("polypact: no error and no value"))
    }
}

/// The entry of a diagnostic in `DIAGNOSTICS`
#[doc(hidden)]
pub trait TyInfo {
    fn ty_info(&self) -> Option<DiagnosticInfo>;
}

impl TyInfo for () {
    fn ty_info(&self) -> Option<DiagnosticInfo> {
        None
    }
}

/// Why there is no value: the syntax errors, or, if there are none, reports of the `#[check]`
/// function of which one at least is an error.
#[derive(Clone, Debug)]
pub struct ParseError {
    pub errors: Vec<SyntaxError>,
    pub diagnostics: Vec<Report<DiagnosticInfo>>,
}

/// The first error, and how many more there are
impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let reports = self.diagnostics.iter().filter(|r| r.level == Level::Error);
        let mut all = self.errors.iter().map(|e| (e.loc, &e.message)).chain(reports.map(|r| (r.loc, &r.message)));
        if let Some((loc, message)) = all.next() {
            write!(f, "{}: {}", loc.start, message)?;
        }
        match all.count() {
            0 => Ok(()),
            1 => f.write_str(" (and 1 more error)"),
            n => write!(f, " (and {} more errors)", n),
        }
    }
}

impl std::error::Error for ParseError {}

/// One token. `kind` is a `TOK_*` constant; kind 1 (ERROR) carries a `SyntaxError`. Its text
/// and value live as long as the input and the arena (`'a`).
#[derive(Clone)]
pub struct Token<'a> {
    pub kind: usize,
    pub value: TyV<'a>,
    pub loc: Loc,
    pub text: &'a str,
}

impl fmt::Debug for Token<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Token({}, {:?}, {})", self.kind, self.text, self.loc)
    }
}

/// Error raised by a semantic action or a conversion function.
#[derive(Clone, Debug)]
pub struct ActionError {
    pub message: String,
    pub loc: Loc,
    // #if locale
    /// As in `SyntaxError`
    #[doc(hidden)]
    pub source: String,
    // #end
}

type TyResult<T> = Result<T, ActionError>;

/// An error of a message without arguments
fn ty_err(message: &str, loc: Loc) -> ActionError {
    ty_fail(&ty_text(message), loc)
}

/// An error of a message that ty_text or ty_msg made
fn ty_fail(message: &str, loc: Loc) -> ActionError {
    let mut e = ActionError {
        message: message.to_string(),
        loc,
        // #if locale
        source: message.to_string(),
        // #end
    };
    // #if locale
    e.message = ty_render(message, &[]);
    // #end
    e
}

/// An action error as a syntax error
fn ty_action_error(e: ActionError) -> SyntaxError {
    SyntaxError {
        loc: e.loc,
        message: e.message,
        expected: vec![],
        found: String::new(),
        // #if locale
        source: e.source,
        // #end
    }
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
    if (0..64).contains(&b) { Ok(a.wrapping_shl(b as u32)) } else { Err(ty_fail(&ty_msg("shift count out of range: {0}", &[&b.to_string()]), loc)) }
}

fn ty_int_shr(a: i64, b: i64, loc: Loc) -> TyResult<i64> {
    if (0..64).contains(&b) { Ok(a >> b) } else { Err(ty_fail(&ty_msg("shift count out of range: {0}", &[&b.to_string()]), loc)) }
}

fn ty_is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn ty_int_of_string(s: &str, loc: Loc) -> TyResult<i64> {
    if !ty_is_digits(s.strip_prefix('-').unwrap_or(s)) {
        return Err(ty_fail(&ty_msg("parse_int: invalid integer {0}", &[&ty_py_repr(s)]), loc));
    }
    s.parse::<i64>().map_err(|_| ty_fail(&ty_msg("parse_int: integer out of range {0}", &[&ty_py_repr(s)]), loc))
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
        return Err(ty_fail(&ty_msg("parse_float: invalid float {0}", &[&ty_py_repr(s)]), loc));
    }
    s.parse::<f64>().map_err(|_| ty_fail(&ty_msg("parse_float: invalid float {0}", &[&ty_py_repr(s)]), loc))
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

/// The location of the symbols of a right-hand side: from the first that is not empty to the last.
#[inline]
fn ty_covered(locs: &[Loc]) -> Loc {
    let end = locs[locs.len() - 1].end;
    let start = locs.iter().find(|l| l.start != l.end).map_or(end, |l| l.start);
    Loc { start, end }
}

/// Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol.
fn ty_range_loc(locs: &[Loc], lo: usize, hi: usize, loc: Loc) -> Loc {
    if lo < hi {
        return ty_covered(&locs[lo..hi]);
    }
    let p = if lo > 0 { locs[lo - 1].end } else { loc.start };
    Loc { start: p, end: p }
}

// ---------------- Lexing ----------------

// TyConvertFn (the lexer's conversion of a token's text to its value) is defined by the includer.

/// The byte string `b` as items of `TY_W` bytes. The tables are byte strings because these compile much
/// faster than arrays of numbers; all their numbers are little-endian.
const fn ty_items<const TY_W: usize>(b: &'static [u8]) -> &'static [[u8; TY_W]] {
    // SAFETY: a [u8; TY_W] has the size of TY_W bytes and the alignment of a byte, and b holds len / TY_W of them
    unsafe { std::slice::from_raw_parts(b.as_ptr() as *const [u8; TY_W], b.len() / TY_W) }
}

/// A table of unsigned numbers of `TY_W` bytes: 1, 2 or 4.
struct TyNums<const TY_W: usize>(&'static [[u8; TY_W]]);

impl<const TY_W: usize> TyNums<TY_W> {
    // #if dialects
    const fn len(&self) -> usize {
        self.0.len()
    }
    // #end
    const fn new(b: &'static [u8]) -> Self {
        TyNums(ty_items(b))
    }
    #[inline(always)]
    fn at(&self, i: usize) -> usize {
        let b = &self.0[i];
        match TY_W {
            1 => b[0] as usize,
            2 => u16::from_le_bytes([b[0], b[1]]) as usize,
            _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize,
        }
    }
}

/// Rows packed by row displacement: the entry of the row at `base`, column `col` is in cell
/// `base + col` if the first field of that cell is `col`. The second is the code plus a bias of half
/// its range. A cell has `TY_W` bytes, 4 or 8: two fields of the same size.
struct TyCells<const TY_W: usize>(&'static [[u8; TY_W]]);

impl<const TY_W: usize> TyCells<TY_W> {
    const BIAS: i64 = 1 << (4 * TY_W - 1);
    const fn new(b: &'static [u8]) -> Self {
        TyCells(ty_items(b))
    }
    /// The biased code, if there is an entry
    #[inline(always)]
    fn at(&self, base: usize, col: usize) -> Option<i64> {
        let b = &self.0[base + col];
        let (c, code) = match TY_W {
            4 => (u16::from_le_bytes([b[0], b[1]]) as usize, u16::from_le_bytes([b[2], b[3]]) as i64),
            _ => (u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize, u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as i64),
        };
        if c == col {
            Some(code)
        } else {
            None
        }
    }
}

// The types of the tables (TyLexClass, TyActBase, ...), the narrowest that fit, are defined by the includer.

/// One DFA for the lexers of all configurations, which differ in the start state. State 0 is dead.
struct TyLexTables {
    byte_class: TyLexClass,
    num_classes: usize,
    trans: TyLexTrans,
    // 0: not accepting, 1: skip, >= 2: terminal
    accept: TyLexAccept,
    start: usize,
    convert: TyConvertFn,
    //@if kept
    // The first kind of a kept skip
    kinds: usize,
    //@end
    //@if contexts
    // Of the codes in accept from special_from on: the kind, the code for convert, and what happens to
    // the lexical context (0: nothing, 1: leave it, 2 + c: enter context c)
    special_from: usize,
    special: &'static [(usize, usize, usize)],
    // By context: where its tokens start, and what messages call it ("" for main)
    starts: &'static [usize],
    contexts: &'static [&'static str],
    //@end
}

impl TyLexTables {
    #[inline(always)]
    fn step(&self, state: usize, b: u8) -> usize {
        self.trans.at(state * self.num_classes + self.byte_class.at(b as usize))
    }
}

/// What a lexer remembers. Matching the longest token may look far ahead for nothing: a comment that is
/// never closed is known to be none only at the end of the input. So that the next one does not do the
/// same again, what such a scan came through (every TY_FAR bytes, a position and state after which no
/// token ended) is remembered, and a scan that comes there stops. So lexing is linear (Reps,
/// "Maximal-munch tokenization in linear time").
#[derive(Clone)]
struct TyFar {
    /// At each multiple of TY_FAR (empty: nothing yet)
    states: Vec<Vec<u32>>,
    /// Up to where
    end: usize,
}

const TY_FAR: usize = 32;

impl TyFar {
    /// The longest match from start on (length and accept code, 0: none), as in TyLexer::next, using and
    /// extending what is remembered
    #[cold]
    //@if contexts
    fn longest_match(&mut self, t: &TyLexTables, first: usize, data: &[u8], start: usize) -> (usize, usize) {
        let (mut state, mut i) = (first, start);
    //@else
    //@- fn longest_match(&mut self, t: &TyLexTables, data: &[u8], start: usize) -> (usize, usize) {
        //@- let (mut state, mut i) = (t.start, start);
        //@end
        let (mut last, mut last_state, mut acc) = (start, state, 0);
        while i < data.len() {
            state = t.step(state, data[i]);
            if state == 0 {
                break;
            }
            i += 1;
            let a = t.accept.at(state);
            if a != 0 {
                (last, last_state, acc) = (i, state, a);
            } else if i % TY_FAR == 0 && i < self.end && self.states[i / TY_FAR].contains(&(state as u32)) {
                break;
            }
        }
        if i - last > 2 * TY_FAR {
            self.states.resize(data.len() / TY_FAR + 1, Vec::new());
            state = last_state;
            for j in last + 1..i {
                state = t.step(state, data[j - 1]);
                if j % TY_FAR == 0 {
                    self.states[j / TY_FAR].push(state as u32);
                }
            }
            self.end = self.end.max(i);
        }
        (last - start, acc)
    }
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

//@if kept
/// A piece of the input that a `skip` with a name matched.
#[derive(Clone, Debug)]
pub struct SkippedText {
    /// A constant of `TokenKind`
    pub kind: usize,
    pub text: String,
    pub loc: Loc,
}

/// What the skips with names matched, in input order: a slice of `SkippedText`, which can also be
/// looked up by the tokens around it.
#[derive(Clone, Debug, Default)]
pub struct SkippedList {
    items: Vec<SkippedText>,
    // For each, where the token before it ends and the one after it starts
    gaps: Vec<(usize, usize)>,
    // The end of the last token, and how many of the gaps have both ends
    end: usize,
    closed: usize,
}

impl SkippedList {
    /// What was skipped right before `loc`, the location of a token or phrase: since the token before it.
    pub fn before(&self, loc: Loc) -> &[SkippedText] {
        let lo = self.gaps.partition_point(|g| g.1 < loc.start.offset);
        let hi = self.gaps.partition_point(|g| g.1 <= loc.start.offset);
        &self.items[lo..hi]
    }

    /// What was skipped right after `loc`, the location of a token or phrase: up to the next token.
    pub fn after(&self, loc: Loc) -> &[SkippedText] {
        let lo = self.gaps.partition_point(|g| g.0 < loc.end.offset);
        let hi = self.gaps.partition_point(|g| g.0 <= loc.end.offset);
        &self.items[lo..hi]
    }

    fn add(&mut self, kind: usize, text: &str, loc: Loc) {
        self.items.push(SkippedText { kind, text: text.to_string(), loc });
        self.gaps.push((self.end, usize::MAX));
    }

    /// A token comes
    fn token(&mut self, loc: Loc) {
        for g in &mut self.gaps[self.closed..] {
            g.1 = loc.start.offset;
        }
        self.closed = self.gaps.len();
        self.end = loc.end.offset;
    }
}

impl std::ops::Deref for SkippedList {
    type Target = [SkippedText];
    fn deref(&self) -> &[SkippedText] {
        &self.items
    }
}

//@end
//@if contexts
/// Lexical contexts nested deeper than this are an error.
const TY_MAX_CONTEXTS: usize = 10_000;

//@end
/// The tokens of a text, made one at a time as they are asked for. The last one is EOF.
#[derive(Clone)]
struct TyLexer<'a> {
    t: &'static TyLexTables,
    text: &'a str,
    pos: Pos,
    /// EOF was returned
    done: bool,
    cx: TyCx<'a>,
    far: TyFar,
    //@if contexts
    // The contexts that were entered, and where; the start state of the innermost
    stack: Vec<(usize, Pos)>,
    start: usize,
    //@end
    //@if kept
    skipped: SkippedList,
    //@end
    //@if pieces
    // Of the kept skip that is being read: its kind, where it starts, and the contexts around it
    piece: Option<(usize, Pos, usize)>,
    //@end
}

fn ty_lexer_new<'a>(t: &'static TyLexTables, text: &'a str, cx: TyCx<'a>) -> TyLexer<'a> {
    //@if modes
    TyLexer {
        t,
        text,
        pos: START_POS,
        done: false,
        cx,
        far: TyFar { states: Vec::new(), end: 0 },
        //@if contexts
        stack: Vec::new(),
        start: t.start,
        //@end
        //@if kept
        skipped: SkippedList::default(),
        //@end
        //@if pieces
        piece: None,
        //@end
    }
    //@else
    //@- TyLexer { t, text, pos: START_POS, done: false, cx, far: TyFar { states: Vec::new(), end: 0 } }
    //@end
}

//@if contexts
impl<'a> TyLexer<'a> {
    /// Leave the context, or enter another, at a text from `pos` on. False if there are too many
    fn step(&mut self, step: usize, pos: Pos) -> bool {
        if step > 1 {
            if self.stack.len() == TY_MAX_CONTEXTS {
                return false;
            }
            self.stack.push((step - 2, pos));
        } else if step == 1 {
            self.stack.pop();
        }
        self.start = self.t.starts[self.stack.last().map_or(0, |c| c.0)];
        true
    }

    fn error(&self, message: String, loc: Loc, found: String, text: &'a str) -> Token<'a> {
        let info = ty_error(loc, message, vec![], found);
        Token { kind: 1, value: ty_err_val(self.cx, &info), loc, text }
    }

    /// Too many contexts: the rest of the input is not read
    #[cold]
    fn too_deep(&mut self, loc: Loc) -> Token<'a> {
        self.stack.clear();
        self.pos = ty_advance(self.text.as_bytes(), loc.end, self.text.len() - loc.end.offset);
        let text = &self.text[loc.start.offset..loc.end.offset];
        let message = ty_msg("lexical contexts are nested too deeply (more than {0})", &[&TY_MAX_CONTEXTS.to_string()]);
        self.error(message, loc, ty_py_repr(text), text)
    }

    /// The error at the end of the input, if it is inside a context with a name
    #[cold]
    fn unclosed(&mut self) -> Option<Token<'a>> {
        let (c, at) = std::mem::take(&mut self.stack).into_iter().rev().find(|c| c.0 > 0)?;
        let message = ty_msg("end of input inside {0}, which begins at {1}", &[&ty_text(self.t.contexts[c]), &format!("{}:{}", at.line, at.col)]);
        Some(self.error(message, Loc { start: self.pos, end: self.pos }, "end of input".into(), ""))
    }
}

//@end
impl<'a> Iterator for TyLexer<'a> {
    type Item = Token<'a>;

    #[inline]
    fn next(&mut self) -> Option<Token<'a>> {
        let (t, text, data) = (self.t, self.text, self.text.as_bytes());
        let n = data.len();
        while self.pos.offset < n {
            let pos = self.pos;
            let start = pos.offset;
            //@if contexts
            let mut state = self.start;
            //@else
            //@- let mut state = t.start;
            //@end
            let mut i = start;
            let (mut last_len, mut last_acc) = (0, 0);
            if start < self.far.end {
                // (Only self.far scans)
                i = n + 3 * TY_FAR;
            }
            while i < n {
                state = t.step(state, data[i]);
                if state == 0 {
                    break;
                }
                i += 1;
                let a = t.accept.at(state);
                if a != 0 {
                    last_len = i - start;
                    last_acc = a;
                }
            }
            if i - start - last_len > 2 * TY_FAR {
                //@if contexts
                (last_len, last_acc) = self.far.longest_match(t, self.start, data, start);
                //@else
                //@- (last_len, last_acc) = self.far.longest_match(t, data, start);
                //@end
            }
            if last_len == 0 {
                // Lexical error: skip one character and hand an error token to the parser
                let ch = text[start..].chars().next().unwrap();
                let end = ty_advance(data, pos, ch.len_utf8());
                let loc = Loc { start: pos, end };
                let r = ty_py_repr(&ch.to_string());
                let info = ty_error(loc, ty_msg("unexpected character {0}", &[&r]), vec![], r);
                self.pos = end;
                //@if kept
                self.skipped.token(loc);
                //@end
                return Some(Token { kind: 1, value: ty_err_val(self.cx, &info), loc, text: &text[start..end.offset] });
            }
            let end = ty_advance(data, pos, last_len);
            self.pos = end;
            if last_acc == 1 {
                continue;
            }
            let lexeme = &text[start..end.offset];
            let loc = Loc { start: pos, end };
            //@if contexts
            let (mut kind, mut conv) = (last_acc, last_acc);
            if last_acc >= t.special_from {
                let step;
                (kind, conv, step) = t.special[last_acc - t.special_from];
                //@if pieces
                if kind >= t.kinds && step > 1 {
                    self.piece = Some((kind, pos, self.stack.len()));
                }
                //@end
                if !self.step(step, pos) {
                    //@if kept
                    self.skipped.token(loc);
                    //@end
                    return Some(self.too_deep(loc));
                }
                //@if pieces
                if let Some((kind, from, depth)) = self.piece {
                    if self.stack.len() == depth {
                        self.skipped.add(kind, &text[from.offset..end.offset], Loc { start: from, end });
                        self.piece = None;
                    }
                    continue;
                }
                //@end
                if kind == 1 {
                    continue;
                }
            }
            //@else
            //@- let kind = last_acc;
            //@end
            //@if kept
            if kind >= t.kinds {
                self.skipped.add(kind, lexeme, loc);
                continue;
            }
            self.skipped.token(loc);
            //@end
            //@if contexts
            return Some(match (t.convert)(conv, lexeme, loc, self.cx) {
            //@else
            //@- return Some(match (t.convert)(kind, lexeme, loc, self.cx) {
            //@end
                None => Token { kind, value: ty_unit(), loc, text: lexeme },
                Some(Ok(v)) => Token { kind, value: v, loc, text: lexeme },
                Some(Err(e)) => {
                    let info = SyntaxError { found: ty_py_repr(lexeme), ..ty_action_error(e) };
                    Token { kind: 1, value: ty_err_val(self.cx, &info), loc, text: lexeme }
                }
            });
        }
        if self.done {
            return None;
        }
        //@if contexts
        if !self.stack.is_empty() {
            if let Some(tok) = self.unclosed() {
                return Some(tok);
            }
        }
        //@end
        self.done = true;
        //@if kept
        self.skipped.token(Loc { start: self.pos, end: self.pos });
        //@end
        Some(Token { kind: 0, value: ty_unit(), loc: Loc { start: self.pos, end: self.pos }, text: "" })
    }
}

// ---------------- Parsing (checkpoint style) ----------------

// TyActionFn (a production's action) is defined by the includer: a fn pointer in generated
// parsers, a closure in `polypact run`.

/// What a syntax error message needs to know about a state (see ty_syntax_error)
struct TyErrInfo {
    // where the list of the categories it expects starts in cats
    expects: usize,
    // what was just read ("": nothing to name)
    ctx: &'static str,
    // +close / -close for bracket states
    bracket: i32,
    // for an opening one, the category in cats of what can come before the closing one
    inside: usize,
}

struct TyParseTables {
    // Actions and gotos: the rows of all configurations are in the same cells, equal ones once.
    // Actions: >= 0 shift target, -1 accept, <= -2 reduce (production = -code - 2); a biased code of 0
    // is the state's most frequent reduction, act_default[state] (a production), kept out of the row
    // so that more rows are equal.
    act_cells: TyActCells,
    goto_cells: TyGotoCells,
    act_base: TyActBase,
    act_default: TyActDefault,
    // The states from this one on only reduce, by act_default, so the parser does it before it reads
    // the next token
    reducing: usize,
    goto_base: TyGotoBase,
    // (lhs, rhs length, action, nesting). The last is for the limit of the depth of the values: 1 if the
    // production adds a level, or 0, then the symbols of whose values it is the largest depth. Empty: it is that
    // of the symbol if there is only one, else it cannot grow with the input and counts as 0
    prods: &'static [(usize, usize, TyActionFn, &'static [u16])],
    term_names: &'static [&'static str],
    // Kernel items of state s, (production, dot): kernels[state_kernel[s]]
    state_kernel: TyStateKernel,
    kernels: &'static [&'static [(usize, usize)]],
    prod_lhs: &'static [&'static str],
    prod_rhs: &'static [&'static [&'static str]],
    // Syntax error messages of state s: errors[state_error[s]]
    state_error: TyStateError,
    errors: &'static [TyErrInfo],
    // Categories: the number of the name in cat_names, the number of terminals, the terminals.
    // A list of them: its length, then where each starts in cats
    cats: TyCat,
    cat_names: &'static [&'static str],
    // GLR (empty unless #[glr]): actions besides the one in the table, by (state, terminal), sorted;
    // #[prefer] of each production; display name of each nonterminal
    extra: &'static [((usize, usize), &'static [i32])],
    prefer: &'static [bool],
    nt_names: &'static [&'static str],
    // Repairs (empty with #[glr]): for each terminal, -1 if a repair never inserts it, -2 if it has no
    // value, -3 if it has one, which a repair with a value cannot make up, else the production
    // computing its value (#[missing]); the nonterminals a repair may insert, with the production
    // computing their value; and #[repair]: whether to try a repair with a value
    repair_terms: &'static [i32],
    repair_nts: &'static [(usize, usize)],
    repair: bool,
    // Whether a rule has the error symbol
    recovers: bool,
    // For each terminal: 1 an opening bracket, -1 a closing one, 0 none
    brackets: &'static [i8],
    //@fx
    // How a token is read (`read_step`): for each terminal with guarded occurrences, its column in the rows,
    // plus 1; the number of columns; for each state and column, where the step starts, or 0; and the steps
    bases: &'static [u16],
    width: usize,
    reads: TyReadRow,
    steps: TyReadStep,
    // Each hidden terminal, which stands for a guarded occurrence, and the terminal of its token
    hidden: &'static [(usize, usize)],
    guard: TyGuardFn,
    //@end
}

impl TyParseTables {
    #[inline]
    fn action(&self, state: usize, term: usize) -> Option<i32> {
        match self.act_cells.at(self.act_base.at(state), term) {
            None => None,
            Some(0) => Some(-(self.act_default.at(state) as i32) - 2),
            Some(code) => Some((code - TyActCells::BIAS) as i32),
        }
    }
    #[inline]
    fn goto_opt(&self, state: usize, nt: usize) -> Option<usize> {
        self.goto_cells.at(self.goto_base.at(state), nt).map(|code| (code - TyGotoCells::BIAS) as usize)
    }
    #[inline]
    fn goto(&self, state: usize, nt: usize) -> usize {
        self.goto_opt(state, nt).expect("polypact: missing goto")
    }
    /// The terminals with an action and their actions, in order
    fn actions(&self, state: usize) -> impl Iterator<Item = (usize, i32)> + '_ {
        (0..self.term_names.len()).filter_map(move |k| self.action(state, k).map(|c| (k, c)))
    }
    fn items(&self, state: usize) -> &'static [(usize, usize)] {
        self.kernels[self.state_kernel.at(state)]
    }
    /// The symbol a state is entered on ("" for a start state)
    fn symbol(&self, state: usize) -> &'static str {
        match self.items(state) {
            [(p, dot), ..] if *dot > 0 => self.prod_rhs[*p][*dot - 1],
            _ => "",
        }
    }
    fn error(&self, state: usize) -> &'static TyErrInfo {
        &self.errors[self.state_error.at(state)]
    }
    /// Whether terminal `kind` is in the category that starts at `at` in `cats`.
    fn in_category(&self, at: usize, kind: usize) -> bool {
        (0..self.cats.at(at + 1)).any(|i| self.cats.at(at + 2 + i) == kind)
    }
    //@fx
    /// What comes first when a token of terminal `kind` is the lookahead in this state. 0: it is plain.
    /// Else a place in `steps`: a 0 and the production of a reduction, or the number of guards to try and
    /// for each twice its hidden terminal, plus 1 if it must be shown first that the stack can take it
    #[inline]
    fn read_step(&self, state: usize, kind: usize) -> usize {
        match self.bases.get(kind) {
            None | Some(0) => 0,
            Some(&b) => self.reads.at(state * self.width + b as usize - 1),
        }
    }
    /// The terminal of the token that `kind` stands for
    fn base(&self, kind: usize) -> usize {
        self.hidden.iter().find(|x| x.0 == kind).map_or(kind, |x| x.1)
    }
    /// The terminals that a token may be read as: its own, then the hidden ones
    fn readings(&self, kind: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::once(kind).chain(self.hidden.iter().filter(move |x| x.1 == kind).map(|x| x.0))
    }
    //@end
}

struct TyFrame<'a> {
    state: usize,
    value: TyV<'a>,
    loc: Loc,
    // How deep the value is nested, if that is known to matter
    depth: u32,
    // There is no value: the phrase has a token made up to find more errors, or its action failed
    void: bool,
    //@fx
    // The states of the handlers after the step that made the frame
    states: TyStates<'a>,
    //@end
    below: Option<TyRc<TyFrame<'a>>>,
}

/// A frame above the stack of env
fn ty_push<'a>(env: &Env<'a>, state: usize, value: TyV<'a>, loc: Loc, depth: u32, void: bool, below: TyRc<TyFrame<'a>>) -> TyRc<TyFrame<'a>> {
    TyRc::new(TyFrame {
        state,
        value,
        loc,
        depth,
        void,
        //@fx
        states: env.states.clone(),
        //@end
        below: Some(below),
    })
}

/// Without this, freeing a stack would recurse to its bottom, and the input decides how deep it is.
impl Drop for TyFrame<'_> {
    fn drop(&mut self) {
        let mut below = self.below.take();
        while let Some(mut f) = below.and_then(TyRc::into_inner) {
            below = f.below.take();
        }
    }
}

/// Number of tokens that must be shifted after an error before a new error is reported (as in yacc).
const TY_ERR_SHIFTS: usize = 3;

/// How many errors a parse finds before it stops, unless the caller says so.
const TY_MAX_ERRORS: usize = 100;

/// How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each
/// level, and stacks are small in some threads.
const TY_MAX_DEPTH: usize = 1000;

/// The depth of the value that a production makes (see `TyParseTables::prods`), of those of its symbols
#[inline(always)]
fn ty_depth(nesting: &[u16], n: usize, of: impl Fn(usize) -> u32) -> u32 {
    match nesting {
        [adds, symbols @ ..] => symbols.iter().fold(0, |d, &i| d.max(of(i as usize))) + *adds as u32,
        [] if n == 1 => of(0),
        [] => 0,
    }
}

#[cold]
fn ty_nested_too_deep(max: u32, loc: Loc) -> ActionError {
    ty_fail(&ty_msg("nested too deeply: more than {0} levels", &[&max.to_string()]), loc)
}

/// The limit as the parsers compare it, which leaves room for one level more. 0: the default
fn ty_max_depth(max: usize) -> u32 {
    if max == 0 { TY_MAX_DEPTH as u32 } else { max.min(u32::MAX as usize - 1) as u32 }
}

struct TyErrList {
    info: SyntaxError,
    // How many there are, with this one
    count: usize,
    rest: Option<TyRc<TyErrList>>,
}

/// As for TyFrame
impl Drop for TyErrList {
    fn drop(&mut self) {
        let mut rest = self.rest.take();
        while let Some(mut e) = rest.and_then(TyRc::into_inner) {
            rest = e.rest.take();
        }
    }
}

type TyErrs = Option<TyRc<TyErrList>>;

fn ty_add_err(rest: TyErrs, info: SyntaxError) -> TyErrs {
    let count = ty_err_count(&rest) + 1;
    Some(TyRc::new(TyErrList { info, count, rest }))
}

fn ty_err_count(e: &TyErrs) -> usize {
    e.as_ref().map_or(0, |e| e.count)
}

fn ty_errs(mut e: &Option<TyRc<TyErrList>>) -> Vec<SyntaxError> {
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
pub struct StackElement<'a> {
    pub state: usize,
    pub symbol: &'static str,
    pub value: TyV<'a>,
    pub loc: Loc,
}

/// An LR(0) item: production number and dot position.
#[derive(Clone, Debug)]
pub struct LrItem {
    pub production: usize,
    pub dot: usize,
    pub lhs: &'static str,
    pub rhs: &'static [&'static str],
}

impl fmt::Display for LrItem {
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
    top: TyRc<TyFrame<'a>>,
    lookahead: Option<Token<'a>>,
    cx: TyCx<'a>,
    max_depth: u32,
    err_shifts: usize,
    // The brackets opened in the tokens that recovery dropped since the error symbol was shifted
    nest: usize,
    errors: TyErrs,
    //@fx
    // The states of the handlers
    states: TyStates<'a>,
    // The terminal as which the lookahead is read, once that is decided (else TY_UNREAD)
    read: usize,
    // The parser before the first reduction that it made only because guarded readings of the lookahead
    // make it: if the token turns out to be plain, the error is about this state
    before: Option<TyRc<Env<'a>>>,
    //@end
}

//@fx
const TY_UNREAD: usize = usize::MAX;

//@end

impl<'a> Env<'a> {
    pub fn state(&self) -> usize {
        self.top.state
    }

    pub fn lookahead(&self) -> Option<&Token<'a>> {
        self.lookahead.as_ref()
    }

    /// Errors reported so far, in input order.
    pub fn errors(&self) -> Vec<SyntaxError> {
        ty_errs(&self.errors)
    }

    /// Names of the terminals that are `acceptable` now (excluding error).
    pub fn expected_tokens(&self) -> Vec<String> {
        //@fx
        let kinds = ty_named(self.tables, &ty_expected(self));
        //@plain
        //- let kinds = ty_expected(self);
        //@end
        kinds.iter().map(|&k| self.tables.term_names[k].to_string()).collect()
    }

    /// Whether feeding terminal `kind` next leads to at least one shift (or accept). True also if
    /// that is not known after 1000 reductions.
    //@fx
    /// Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits.
    //@end
    pub fn acceptable(&self, kind: usize) -> bool {
        let t = self.tables;
        let fits = |kind| ty_feed(t, self.top.clone(), kind, TY_TRIAL_STEPS).is_some();
        //@fx
        kind < t.term_names.len() && t.readings(kind).any(fits)
        //@plain
        //- kind < t.term_names.len() && fits(kind)
        //@end
    }
    //@fx

    /// The states of the handlers.
    pub fn states(&self) -> TyStates<'a> {
        self.states.clone()
    }
    //@end

    /// Top of the stack, or None if the stack holds only the start state.
    pub fn top(&self) -> Option<StackElement<'a>> {
        let f = &self.top;
        f.below.as_ref()?;
        Some(StackElement { state: f.state, symbol: self.tables.symbol(f.state), value: f.value.clone(), loc: f.loc })
    }

    /// This state with the top stack entry removed, or None if the stack holds only the start state.
    pub fn pop(&self) -> Option<Env<'a>> {
        let below = self.top.below.clone()?;
        let mut e = self.clone();
        e.top = below;
        //@fx
        ty_unread(&mut e);
        //@end
        Some(e)
    }

    /// Stack entries from bottom to top (the start state is not included).
    pub fn stack(&self) -> Vec<StackElement<'a>> {
        let mut out = Vec::new();
        let mut f = self.top.clone();
        while let Some(b) = f.below.clone() {
            out.push(StackElement { state: f.state, symbol: self.tables.symbol(f.state), value: f.value.clone(), loc: f.loc });
            f = b;
        }
        out.reverse();
        out
    }

    /// Kernel LR(0) items of a state (the current state by default).
    pub fn items(&self, state: Option<usize>) -> Vec<LrItem> {
        let t = self.tables;
        t.items(state.unwrap_or(self.top.state))
            .iter()
            .map(|&(p, dot)| LrItem { production: p, dot, lhs: t.prod_lhs[p], rhs: t.prod_rhs[p] })
            .collect()
    }

    /// A production as a completed item (the dot at the end), e.g. that of AboutToReduce.
    pub fn production(&self, p: usize) -> LrItem {
        let t = self.tables;
        LrItem { production: p, dot: t.prod_rhs[p].len(), lhs: t.prod_lhs[p], rhs: t.prod_rhs[p] }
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
    // The production whose action failed
    reduce: Option<usize>,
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
    //@fx
    Accepted { value: TyV<'a>, errors: Vec<SyntaxError>, states: TyStates<'a> },
    //@plain
    //- Accepted { value: TyV<'a>, errors: Vec<SyntaxError> },
    //@end
    /// Recovery failed. `error` is the first reported error.
    Rejected { error: SyntaxError, errors: Vec<SyntaxError> },
}

fn ty_offer<'a>(env: &Env<'a>, tok: Token<'a>) -> Checkpoint<'a> {
    let mut e = env.clone();
    if tok.kind == 1 {
        // An error token from the lexer has already been diagnosed: record it as is
        e.errors = ty_add_err(e.errors.take(), ty_token_error(&tok));
    }
    e.lookahead = Some(tok);
    //@fx
    e.read = TY_UNREAD;
    e.before = None;
    //@end
    ty_decide(e)
}
//@fx

/// Offer a token that a repair makes up: it is plain, whatever its guards say
fn ty_offer_plain<'a>(env: &Env<'a>, tok: Token<'a>) -> Checkpoint<'a> {
    let mut e = env.clone();
    e.read = tok.kind;
    e.before = None;
    e.lookahead = Some(tok);
    ty_decide(e)
}

/// The parser with the states of the frame on top, and nothing decided about the lookahead: what has been
/// dropped from the stack has no effects
fn ty_unread(env: &mut Env<'_>) {
    env.states = env.top.states.clone();
    env.read = TY_UNREAD;
    env.before = None;
}

/// What to do with the lookahead
enum TyRead {
    /// It is read as this terminal
    As(usize),
    /// A reduction comes first, whichever way it is read
    Reduce(usize),
    /// A guard raised an error
    Failed(SyntaxError),
}

/// Decide how to read the lookahead: by the first guard that is true, or plainly
fn ty_read<'a>(env: &mut Env<'a>, la: &Token<'a>) -> TyRead {
    if env.read != TY_UNREAD {
        return TyRead::As(env.read);
    }
    let t = env.tables;
    let at = t.read_step(env.top.state, la.kind);
    let mut read = la.kind;
    if at > 0 {
        let n = t.steps.at(at);
        if n == 0 {
            if env.before.is_none() && t.action(env.top.state, la.kind).is_none() {
                env.before = Some(TyRc::new(env.clone()));
            }
            return TyRead::Reduce(t.steps.at(at + 1));
        }
        ty_set_states(env.cx, &env.states);
        for i in 1..=n {
            let (k, probe) = (t.steps.at(at + i) / 2, t.steps.at(at + i) % 2 == 1);
            if probe && ty_feed(t, env.top.clone(), k, usize::MAX).is_none() {
                continue;
            }
            match (t.guard)(k, &la.value, la.loc, env.cx) {
                Ok(false) => {}
                Ok(true) => {
                    read = k;
                    break;
                }
                Err(e) => return TyRead::Failed(ty_action_error(e)),
            }
        }
        env.states = ty_get_states(env.cx);
    }
    env.read = read;
    TyRead::As(read)
}

/// The terminals of `kinds` that a message or a list of expected tokens names: a hidden one adds nothing
/// where its token is expected too, and several may have the same name
fn ty_named(t: &TyParseTables, kinds: &[usize]) -> Vec<usize> {
    let mut named: Vec<usize> = Vec::new();
    for &k in kinds {
        let base = t.base(k);
        if (base == k || !kinds.contains(&base)) && !named.iter().any(|&x| t.term_names[x] == t.term_names[k]) {
            named.push(k);
        }
    }
    named
}
//@end

impl<'a> Checkpoint<'a> {
    /// Feed the next token (only valid on InputNeeded).
    pub fn offer(&self, tok: Token<'a>) -> Checkpoint<'a> {
        let Checkpoint::InputNeeded(env) = self else { panic!("offer: the parser does not need input") };
        ty_offer(env, ty_check_token(env.tables, env.cx, tok))
    }

    /// This parser (only valid on InputNeeded) with another limit of how deep values may be nested, as
    /// `ParseOptions::max_depth`.
    pub fn with_max_depth(&self, max_depth: usize) -> Checkpoint<'a> {
        let Checkpoint::InputNeeded(env) = self else { panic!("with_max_depth: the parser does not need input") };
        Checkpoint::InputNeeded(Env { max_depth: ty_max_depth(max_depth), ..env.clone() })
    }

    /// Continue (only valid on Shifting, AboutToReduce and HandlingError).
    pub fn resume(&self) -> Checkpoint<'a> {
        match self {
            Checkpoint::Shifting { after, .. } => ty_decide(after.clone()),
            Checkpoint::AboutToReduce { env, production } => match ty_reduce(env, *production) {
                Ok(e) => ty_decide(e),
                Err(e) => {
                    let info = ty_action_error(e);
                    let n = env.tables.prods[*production].1;
                    Checkpoint::HandlingError(HandlingError { env: env.clone(), error: Some(info.clone()), info, pop: n, reduce: Some(*production), consume: false })
                }
            },
            Checkpoint::HandlingError(h) => match ty_leave(h) {
                Some(env) => ty_decide(env),
                None => ty_recover(h),
            },
            _ => panic!("resume: nothing to resume"),
        }
    }
}

//@fx
fn ty_start<'a>(t: &'static TyParseTables, state: usize, cx: TyCx<'a>, states: TyStates<'a>) -> Checkpoint<'a> {
//@plain
//- fn ty_start<'a>(t: &'static TyParseTables, state: usize, cx: TyCx<'a>) -> Checkpoint<'a> {
//@end
    let bottom = TyFrame {
        state,
        value: ty_unit(),
        loc: NO_LOC,
        depth: 0,
        void: false,
        //@fx
        states: states.clone(),
        //@end
        below: None,
    };
    Checkpoint::InputNeeded(Env {
        tables: t,
        top: TyRc::new(bottom),
        lookahead: None,
        cx,
        max_depth: TY_MAX_DEPTH as u32,
        err_shifts: 0,
        nest: 0,
        errors: None,
        //@fx
        states,
        read: TY_UNREAD,
        before: None,
        //@end
    })
}

fn ty_token_error(tok: &Token<'_>) -> SyntaxError {
    match ty_val_err(&tok.value) {
        Some(e) => e,
        None => ty_error(tok.loc, ty_text("invalid token"), vec![], ty_py_repr(tok.text)),
    }
}

/// The production by which the state reduces whatever the next token is. Right after a recovery the
/// token is read first: if the action fails, that token is discarded, so recovery comes to an end.
fn ty_reducing(env: &Env<'_>) -> Option<usize> {
    let (t, s) = (env.tables, env.top.state);
    (s >= t.reducing && (env.lookahead.is_some() || env.err_shifts < TY_ERR_SHIFTS)).then(|| t.act_default.at(s))
}

fn ty_decide(env: Env<'_>) -> Checkpoint<'_> {
    if let Some(production) = ty_reducing(&env) {
        return Checkpoint::AboutToReduce { env, production };
    }
    let Some(la) = env.lookahead.clone() else { return Checkpoint::InputNeeded(env) };
    let t = env.tables;
    //@fx
    let mut env = env;
    let kind = match ty_read(&mut env, &la) {
        TyRead::As(kind) => kind,
        TyRead::Reduce(production) => return Checkpoint::AboutToReduce { env, production },
        TyRead::Failed(info) => {
            return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, reduce: None, consume: false });
        }
    };
    //@plain
    //- let kind = la.kind;
    //@end
    let Some(code) = t.action(env.top.state, kind) else {
        if la.kind == 1 {
            return Checkpoint::HandlingError(HandlingError { info: ty_token_error(&la), env, error: None, pop: 0, reduce: None, consume: true });
        }
        let info = ty_syntax_error(&env);
        if env.err_shifts == 0 {
            return Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: 0, reduce: None, consume: false });
        }
        // Suppressed: the error symbol keeps carrying the most recently reported error
        let last = env.errors.as_ref().map(|e| e.info.clone()).unwrap_or(info);
        return Checkpoint::HandlingError(HandlingError { env, error: None, info: last, pop: 0, reduce: None, consume: false });
    };
    if code >= 0 {
        let (value, n): (TyV<'_>, usize) =
            if la.kind == 1 { (ty_err_val(env.cx, &ty_token_error(&la)), TY_ERR_SHIFTS) } else { (la.value.clone(), env.err_shifts.saturating_sub(1)) };
        let mut after = env.clone();
        after.top = ty_push(&env, code as usize, value, la.loc, 0, false, env.top.clone());
        after.lookahead = None;
        after.err_shifts = n;
        return Checkpoint::Shifting { before: env, after };
    }
    if code == -1 {
        return Checkpoint::Accepted {
            value: env.top.value.clone(),
            errors: env.errors(),
            //@fx
            states: env.states,
            //@end
        };
    }
    Checkpoint::AboutToReduce { env, production: (-code - 2) as usize }
}

fn ty_only_reduction(t: &TyParseTables, state: usize) -> Option<usize> {
    let mut prod: Option<usize> = None;
    for (_, code) in t.actions(state) {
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

/// Recovery drops tokens until one fits, but not past the end of what has the error:
/// - if the token closes the brackets around it, what has the error goes, and the parser continues inside
///   the brackets without it;
/// - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
///   the token outside of them, after an `error` in place of what has the brackets if it takes one there.
///
/// None if this is not so.
fn ty_leave<'a>(h: &HandlingError<'a>) -> Option<Env<'a>> {
    let e = &h.env;
    let t = e.tables;
    let k = e.lookahead.as_ref()?.kind;
    let closes = t.brackets[k] == -1;
    if h.consume || h.pop > 0 || h.error.is_some() || e.err_shifts != TY_ERR_SHIFTS || e.nest > 0 || !(closes || t.recovers) {
        return None;
    }
    let mut budget = TY_TRIAL_STEPS as i64;
    let mut closed: Vec<i32> = Vec::new();
    // Whether the parser is outside of the brackets around the error
    let mut left = false;
    let mut top = e.top.clone();
    let Loc { mut start, mut end } = top.loc;
    while budget > 0 {
        budget -= 1;
        top = top.below.clone()?;
        let mut env = e.clone();
        if closes && ty_repair_step(t, top.clone(), k, &mut budget).0 != 2 {
            env.top = top;
            //@fx
            ty_unread(&mut env);
            //@end
            return Some(env);
        }
        if closes || left {
            if let Some(code) = t.action(top.state, 1).filter(|&c| c >= 0) {
                if ty_repair_step(t, ty_repair_frame(code as usize, top.clone()), k, &mut budget).0 != 2 {
                    //@fx
                    env.top = top.clone();
                    ty_unread(&mut env);
                    //@end
                    env.top = ty_push(&env, code as usize, ty_err_val(e.cx, &h.info), Loc { start, end }, 0, false, top);
                    return Some(env);
                }
            }
        }
        let err = t.error(top.state);
        let b = err.bracket;
        if b < 0 {
            closed.push(-b);
        } else if b > 0 && closed.last() == Some(&b) {
            closed.pop();
        } else if b > 0 {
            if !closed.is_empty() || !t.recovers || b == k as i32 || t.in_category(err.inside, k) {
                return None;
            }
            left = true;
        }
        if top.loc.start.offset < start.offset {
            start = top.loc.start;
        }
        if top.loc.end.offset > end.offset {
            end = top.loc.end;
        }
    }
    None
}

/// yacc-style recovery: pop to a state that can shift error, then shift it.
/// See the Python runtime for the exact rules; all languages must behave identically.
fn ty_try_recover<'a>(h: &HandlingError<'a>) -> Result<Checkpoint<'a>, TyErrs> {
    let e = &h.env;
    let t = e.tables;
    let mut errors = e.errors.clone();
    if let Some(err) = &h.error {
        errors = ty_add_err(errors, err.clone());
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
    let mut top = e.top.clone();
    for _ in 0..h.pop {
        cover(top.loc);
        top = top.below.clone().unwrap();
    }
    let mut la = e.lookahead.clone();
    let mut nest = 0;
    if let Some(tok) = &e.lookahead {
        cover(tok.loc);
        if h.consume {
            la = None;
        } else if e.err_shifts == TY_ERR_SHIFTS {
            // Recovery just happened and this token still does not fit: discard it
            if tok.kind == 0 {
                return Err(errors);
            }
            la = None;
            nest = match t.brackets[tok.kind] {
                1 => e.nest + 1,
                -1 => e.nest.saturating_sub(1),
                _ => e.nest,
            };
        }
    }
    let mut popped = false;
    let code = loop {
        if let Some(c) = t.action(top.state, 1) {
            if c >= 0 {
                break c as usize;
            }
        }
        let red = if popped { None } else { ty_only_reduction(t, top.state) };
        if let Some(red) = red {
            // Default reduction: the state can only reduce, so finish that phrase instead of discarding it
            let mut env = e.clone();
            env.top = top.clone();
            //@fx
            ty_unread(&mut env);
            //@end
            match ty_reduce(&env, red) {
                Ok(next) => top = next.top,
                Err(err) => {
                    let info = ty_action_error(err);
                    errors = ty_add_err(errors, info);
                    for _ in 0..t.prods[red].1 {
                        cover(top.loc);
                        top = top.below.clone().unwrap();
                    }
                    popped = true;
                }
            }
            continue;
        }
        let Some(below) = top.below.clone() else { return Err(errors) };
        cover(top.loc);
        top = below;
        popped = true;
    };
    let (lo, hi) = span.unwrap_or((top.loc.end, top.loc.end));
    let mut after = e.clone();
    //@fx
    after.top = top.clone();
    ty_unread(&mut after);
    //@end
    after.top = ty_push(&after, code, ty_err_val(e.cx, &h.info), Loc { start: lo, end: hi }, 0, false, top);
    after.lookahead = la;
    after.err_shifts = TY_ERR_SHIFTS;
    after.nest = nest;
    after.errors = errors;
    Ok(Checkpoint::Shifting { before: e.clone(), after })
}

fn ty_recover<'a>(h: &HandlingError<'a>) -> Checkpoint<'a> {
    ty_try_recover(h).unwrap_or_else(|errors| {
        let errors = ty_errs(&errors);
        let first = errors.first().cloned().unwrap_or_else(|| h.info.clone());
        Checkpoint::Rejected { error: first, errors }
    })
}

fn ty_reduce<'a>(env: &Env<'a>, prod: usize) -> TyResult<Env<'a>> {
    let t = env.tables;
    let (lhs, n, fun, nesting) = t.prods[prod];
    let mut vals: Vec<TyV<'a>> = Vec::with_capacity(n);
    let mut locs: Vec<Loc> = Vec::with_capacity(n);
    let mut depths: Vec<u32> = Vec::with_capacity(n);
    let mut void = false;
    let mut f = env.top.clone();
    for _ in 0..n {
        vals.push(f.value.clone());
        locs.push(f.loc);
        depths.push(f.depth);
        void |= f.void;
        f = f.below.clone().unwrap();
    }
    vals.reverse();
    locs.reverse();
    depths.reverse();
    let loc = if n > 0 { ty_covered(&locs) } else { Loc { start: f.loc.end, end: f.loc.end } };
    // The action does not run without the values
    let depth = if void { 0 } else { ty_depth(nesting, n, |i| depths[i]) };
    if depth > env.max_depth {
        return Err(ty_nested_too_deep(env.max_depth, loc));
    }
    //@fx
    ty_set_states(env.cx, &env.states);
    //@end
    let value = if void { ty_unit() } else { fun(&vals, &locs, loc, env.cx)? };
    let mut e = env.clone();
    //@fx
    e.states = ty_get_states(env.cx);
    //@end
    e.top = ty_push(&e, t.goto(f.state, lhs), value, loc, depth, void, f);
    Ok(e)
}

/// The parser after a reduction whose action failed: it goes on without the value.
fn ty_reduce_void<'a>(h: &HandlingError<'a>, prod: usize) -> Env<'a> {
    let mut e = h.env.clone();
    let (lhs, n, ..) = e.tables.prods[prod];
    let mut f = e.top.clone();
    let end = f.loc.end;
    let mut start = end;
    for _ in 0..n {
        if f.loc.start != f.loc.end {
            start = f.loc.start;
        }
        f = f.below.clone().unwrap();
    }
    //@fx
    e.states = e.top.states.clone();
    //@end
    e.top = ty_push(&e, e.tables.goto(f.state, lhs), ty_unit(), Loc { start, end }, 0, true, f);
    if let Some(err) = &h.error {
        e.errors = ty_add_err(e.errors.take(), err.clone());
    }
    e
}

/// The reductions one terminal may cause when it is only tried. With more, it counts as taken: an
/// error must not cost a walk down a stack as deep as the input is long for each terminal.
const TY_TRIAL_STEPS: usize = 1000;

/// Run the reductions terminal `kind` causes, at most `steps`, and shift it, on states only (no
/// values). None if `kind` is an error there. Accepting returns the frame unchanged.
fn ty_feed<'a>(t: &TyParseTables, mut top: TyRc<TyFrame<'a>>, kind: usize, mut steps: usize) -> Option<TyRc<TyFrame<'a>>> {
    loop {
        let code = t.action(top.state, kind)?;
        if code == -1 {
            return Some(top);
        }
        if code >= 0 {
            return Some(ty_repair_frame(code as usize, top));
        }
        if steps == 0 {
            return Some(top);
        }
        steps -= 1;
        let (lhs, n, ..) = t.prods[(-code - 2) as usize];
        let mut f = top.clone();
        for _ in 0..n {
            f = f.below.clone().unwrap();
        }
        top = ty_repair_frame(t.goto(f.state, lhs), f);
    }
}

/// The terminals of the state's row that the parser would take with this stack, but for error: a
/// lookahead of a reduction may be an error after it, since a state serves several contexts.
fn ty_expected(env: &Env<'_>) -> Vec<usize> {
    let t = env.tables;
    t.actions(env.top.state).map(|(k, _)| k).filter(|&k| k != 1 && ty_feed(t, env.top.clone(), k, TY_TRIAL_STEPS).is_some()).collect()
}

/// With more alternatives than this, a message does not name what is expected
const TY_MAX_ALTERNATIVES: usize = 8;

/// What a message says that the states `at` expect, whose terminals are `kinds` ("": nothing), and
/// whether that is a single category. A category stands for its terminals only if all of them are in `kinds`;
/// the others are named if they are in `named`.
fn ty_describe(t: &TyParseTables, at: &[usize], kinds: &[usize], named: &[usize]) -> (String, bool) {
    let mut names: Vec<&str> = Vec::new();
    let mut rest = named.to_vec();
    let mut covered: Vec<usize> = Vec::new();
    let lists = at.iter().map(|&s| t.error(s).expects);
    for c in lists.flat_map(|list| (1..=t.cats.at(list)).map(move |i| t.cats.at(list + i))) {
        let terms: Vec<usize> = (0..t.cats.at(c + 1)).map(|j| t.cats.at(c + 2 + j)).collect();
        if terms.iter().all(|k| kinds.contains(k)) && !terms.iter().all(|k| covered.contains(k)) {
            rest.retain(|k| !terms.contains(k));
            covered.extend(terms);
            let name = t.cat_names[t.cats.at(c)];
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    let single = names.len() == 1 && rest.is_empty();
    names.extend(rest.iter().map(|&k| t.term_names[k]));
    if names.is_empty() || names.len() > TY_MAX_ALTERNATIVES {
        return (String::new(), single);
    }
    let mut desc = ty_text(names[0]);
    for (i, name) in names.iter().enumerate().skip(1) {
        let t = if i + 1 < names.len() { "{0}, {1}" } else { "{0} or {1}" };
        desc = ty_msg(t, &[&desc, &ty_text(name)]);
    }
    (desc, single)
}

/// The message about a token where `desc` ("": too much to say) is expected after `ctx`
fn ty_unexpected(desc: &str, ctx: &str, found: &str) -> String {
    let ctx = &ty_quote(ctx);
    match (desc, ctx.as_str()) {
        ("", "") => ty_msg("unexpected {0}", &[found]),
        ("", _) => ty_msg("unexpected {0} after {1}", &[found, ctx]),
        (_, "") => ty_msg("expected {0}, found {1}", &[desc, found]),
        _ => ty_msg("expected {0} after {1}, found {2}", &[desc, ctx, found]),
    }
}

fn ty_syntax_error(env: &Env<'_>) -> SyntaxError {
    //@fx
    let env = env.before.as_deref().unwrap_or(env);
    let kinds = &ty_expected(env);
    let named = &ty_named(env.tables, kinds);
    //@plain
    //- let kinds = &ty_expected(env);
    //- let named = kinds;
    //@end
    let la = env.lookahead.as_ref().unwrap();
    let t = env.tables;
    let s = env.top.state;
    let found = if la.kind == 0 { "end of input".to_string() } else { t.term_names[la.kind].to_string() };
    let expected: Vec<String> = named.iter().map(|&k| t.term_names[k].to_string()).collect();
    let info = t.error(s);
    let (desc, single) = ty_describe(t, &[s], kinds, named);
    // Tokens whose insertion would let the parser take the lookahead
    let fits: Vec<usize> = kinds
        .iter()
        .copied()
        .filter(|&k| k > 1 && ty_feed(t, env.top.clone(), k, TY_TRIAL_STEPS).and_then(|f| ty_feed(t, f, la.kind, TY_TRIAL_STEPS)).is_some())
        .collect();
    let mut msg = if single || fits.len() != 1 {
        ty_unexpected(&desc, info.ctx, &ty_text(&found))
    } else if la.kind == 0 {
        ty_msg("expected {0} at end of input", &[&ty_text(t.term_names[fits[0]])])
    } else {
        ty_msg("expected {0} before {1}", &[&ty_text(t.term_names[fits[0]]), &ty_text(&found)])
    };
    // The innermost unclosed bracket, if inserting its closing bracket would fix the error
    let mut pending: Vec<i32> = Vec::new();
    let mut fr = env.top.clone();
    while let Some(below) = fr.below.clone() {
        let b = t.error(fr.state).bracket;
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
                    let args = [&msg, &ty_text(t.symbol(fr.state)), &p.to_string(), &ty_text(t.term_names[b as usize])];
                    msg = ty_msg("{0}; {1} at {2} has no matching {3}", &args.map(|a| a.as_str()));
                }
                break;
            }
        }
        fr = below;
    }
    ty_error(la.loc, msg, expected, found)
}

/// Where the fast loop stopped
enum TyFastEnd<'a> {
    Accepted(TyV<'a>),
    //@fx
    /// At the first error
    Stopped,
    //@plain
    //- /// At the first error: the checkpoint the checkpoint API would have reached there, and a lexer
    //- /// error token still to be offered to it (then the checkpoint is InputNeeded)
    //- Stopped(Checkpoint<'a>, Option<Token<'a>>),
    //@end
}
//@fx

/// Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack
fn ty_shiftable(t: &TyParseTables, states: &[TySlot], kind: usize) -> bool {
    // The stack is the first `n` of `states`, then `more`
    let (mut n, mut more) = (states.len(), Vec::new());
    loop {
        let state = more.last().copied().unwrap_or(states[n - 1].state as usize);
        match t.action(state, kind) {
            None => return false,
            Some(code) if code >= -1 => return true,
            Some(code) => {
                let (lhs, len, _, _) = t.prods[(-code - 2) as usize];
                let above = len.min(more.len());
                more.truncate(more.len() - above);
                n -= len - above;
                let state = more.last().copied().unwrap_or(states[n - 1].state as usize);
                more.push(t.goto(state, lhs));
            }
        }
    }
}
//@end

/// A state on the stack of the loop, and how deep the value there is nested
#[derive(Clone, Copy)]
struct TySlot {
    state: u32,
    depth: u32,
}

impl TySlot {
    #[inline(always)]
    fn new(state: usize, depth: u32) -> TySlot {
        TySlot { state: state as u32, depth }
    }
}

/// The parsing loop without checkpoints: plain vectors for the stack, no intermediate states.
fn ty_fast<'a>(t: &'static TyParseTables, state: usize, it: &mut impl Iterator<Item = Token<'a>>, last: &mut Option<Token<'a>>, max_depth: u32, x: TyCx<'a>) -> TyFastEnd<'a> {
    let mut states: Vec<TySlot> = vec![TySlot::new(state, 0)];
    let mut values: Vec<TyV<'a>> = vec![ty_unit()];
    let mut locs: Vec<Loc> = vec![NO_LOC];
    let mut state = state;
    // Run the action of a production; the new state is on the stacks
    macro_rules! reduce {
        ($prod:expr, $tok:expr) => {{
            let (lhs, n, fun, nesting) = t.prods[$prod];
            let base = values.len() - n;
            let loc = if n > 0 { ty_covered(&locs[base..]) } else { Loc { start: locs[base - 1].end, end: locs[base - 1].end } };
            let depth = ty_depth(nesting, n, |i| states[base + i].depth);
            match if depth > max_depth { Err(ty_nested_too_deep(max_depth, loc)) } else { fun(&values[base..], &locs[base..], loc, x) } {
                Ok(value) if n == 1 => {
                    state = t.goto(states[base - 1].state as usize, lhs);
                    states[base] = TySlot::new(state, depth);
                    values[base] = value;
                }
                Ok(value) => {
                    states.truncate(base);
                    values.truncate(base);
                    locs.truncate(base);
                    state = t.goto(states[base - 1].state as usize, lhs);
                    states.push(TySlot::new(state, depth));
                    values.push(value);
                    locs.push(loc);
                }
                //@fx
                Err(_) => return TyFastEnd::Stopped,
                //@plain
                //- Err(e) => {
                //-     let info = ty_action_error(e);
                //-     let env = ty_env_of(t, &states, &values, &locs, $tok, max_depth, x);
                //-     return TyFastEnd::Stopped(Checkpoint::HandlingError(HandlingError { env, error: Some(info.clone()), info, pop: n, reduce: Some($prod), consume: false }), None);
                //- }
                //@end
            }
        }};
    }
    loop {
        // What needs no token comes before reading it
        while state >= t.reducing {
            reduce!(t.act_default.at(state), None);
        }
        let tok = it.next().or_else(|| last.clone()).expect("polypact: token sequence must end with EOF");
        if tok.kind == 0 {
            *last = Some(tok.clone());
        }
        //@fx
        if tok.kind == 1 {
            return TyFastEnd::Stopped;
        }
        // As which terminal it is read, and whether that is decided
        let mut kind = tok.kind;
        let mut decided = false;
        'read: loop {
            let at = if decided { 0 } else { t.read_step(state, tok.kind) };
            if at > 0 {
                let n = t.steps.at(at);
                if n == 0 {
                    reduce!(t.steps.at(at + 1), Some(tok));
                    while state >= t.reducing {
                        reduce!(t.act_default.at(state), Some(tok));
                    }
                    continue 'read;
                }
                for i in 1..=n {
                    let y = t.steps.at(at + i);
                    if y % 2 == 1 && !ty_shiftable(t, &states, y / 2) {
                        continue;
                    }
                    match (t.guard)(y / 2, &tok.value, tok.loc, x) {
                        Ok(false) => {}
                        Ok(true) => {
                            kind = y / 2;
                            break;
                        }
                        Err(_) => return TyFastEnd::Stopped,
                    }
                }
            }
            decided = true;
            let Some(code) = t.action(state, kind) else { return TyFastEnd::Stopped };
        //@plain
        //- if tok.kind == 1 {
        //-     return TyFastEnd::Stopped(Checkpoint::InputNeeded(ty_env_of(t, &states, &values, &locs, None, max_depth, x)), Some(tok));
        //- }
        //- loop {
        //-     let Some(code) = t.action(state, tok.kind) else {
        //-         return TyFastEnd::Stopped(ty_decide(ty_env_of(t, &states, &values, &locs, Some(tok), max_depth, x)), None);
        //-     };
        //@end
            if code >= 0 {
                state = code as usize;
                states.push(TySlot::new(state, 0));
                values.push(tok.value.clone());
                locs.push(tok.loc);
                break;
            }
            if code == -1 {
                return TyFastEnd::Accepted(values.pop().unwrap());
            }
            reduce!((-code - 2) as usize, Some(tok));
            while state >= t.reducing {
                reduce!(t.act_default.at(state), Some(tok));
            }
        }
    }
}

//@plain
//- /// The persistent Env of a stack held in vectors
//- fn ty_env_of<'a>(t: &'static TyParseTables, states: &[TySlot], values: &[TyV<'a>], locs: &[Loc], la: Option<Token<'a>>, max_depth: u32, x: TyCx<'a>) -> Env<'a> {
//-     let mut top: Option<TyRc<TyFrame<'a>>> = None;
//-     for i in 0..states.len() {
//-         top = Some(TyRc::new(TyFrame { state: states[i].state as usize, value: values[i].clone(), loc: locs[i], depth: states[i].depth, void: false, below: top }));
//-     }
//-     Env { tables: t, top: top.unwrap(), lookahead: la, cx: x, max_depth, err_shifts: 0, nest: 0, errors: None }
//- }
//-
//@end
/// The errors, if there are as many as the caller wants
fn ty_full(cp: &Checkpoint<'_>, max: usize) -> Option<Vec<SyntaxError>> {
    let (env, last) = match cp {
        Checkpoint::InputNeeded(env) | Checkpoint::AboutToReduce { env, .. } | Checkpoint::Shifting { after: env, .. } => (env, None),
        Checkpoint::HandlingError(h) => (&h.env, h.error.as_ref()),
        _ => return None,
    };
    if ty_err_count(&env.errors) + usize::from(last.is_some()) < max {
        return None;
    }
    let mut out = ty_errs(&env.errors);
    out.extend(last.cloned());
    Some(ty_first(&out, max))
}

/// Parse, and go on after errors, up to `max` of them: the value, if there is one, and the errors.
//@fx
///
/// In the fast loop there is one version of the states of the handlers, the current one. To go on after an
/// error takes those there were at every frame of the stack, so the parse starts again, with the loop that
/// keeps them. (Actions and conversions are pure.)
fn ty_run<'a>(t: &'static TyParseTables, state: usize, tokens: impl Iterator<Item = Token<'a>> + Clone, max: usize, max_depth: usize, x: TyCx<'a>, states: TyStates<'a>) -> (Option<TyV<'a>>, Vec<SyntaxError>) {
    ty_set_states(x, &states);
    match ty_fast(t, state, &mut tokens.clone(), &mut None, ty_max_depth(max_depth), x) {
        TyFastEnd::Accepted(v) => (Some(v), vec![]),
        TyFastEnd::Stopped => ty_go_on(t, ty_start(t, state, x, states).with_max_depth(max_depth), &mut { tokens }, None, max),
    }
}
//@plain
//- fn ty_run<'a>(t: &'static TyParseTables, state: usize, mut tokens: impl Iterator<Item = Token<'a>>, max: usize, max_depth: usize, x: TyCx<'a>) -> (Option<TyV<'a>>, Vec<SyntaxError>) {
//-     let mut last: Option<Token<'a>> = None;
//-     match ty_fast(t, state, &mut tokens, &mut last, ty_max_depth(max_depth), x) {
//-         TyFastEnd::Accepted(v) => (Some(v), vec![]),
//-         TyFastEnd::Stopped(Checkpoint::InputNeeded(env), Some(tok)) => ty_go_on(t, ty_offer(&env, tok), &mut tokens, last, max),
//-         TyFastEnd::Stopped(cp, _) => ty_go_on(t, cp, &mut tokens, last, max),
//-     }
//- }
//@end

/// EOF after the last token
fn ty_end<'a>(last: Option<&Token<'a>>) -> Token<'a> {
    let end = last.map_or(NO_LOC.end, |last| last.loc.end);
    Token { kind: 0, value: ty_unit(), loc: Loc { start: end, end }, text: "" }
}

/// The rest of a parse, from the first error on.
///
/// With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is
/// tried first. If neither helps, the parser still goes on to find more errors, but there is no value
/// then: it leaves out a token of a lexical error, does without the value of an action that failed, and
/// makes up tokens where one is missing. Actions run only where all their values are there.
fn ty_go_on<'a>(t: &'static TyParseTables, mut cp: Checkpoint<'a>, tokens: &mut dyn Iterator<Item = Token<'a>>, last: Option<Token<'a>>, max: usize) -> (Option<TyV<'a>>, Vec<SyntaxError>) {
    let max = if max == 0 { TY_MAX_ERRORS } else { max };
    let mut rest = ty_rest(&cp, tokens, last);
    loop {
        if let Some(errors) = ty_full(&cp, max) {
            return (None, errors);
        }
        cp = match &cp {
            Checkpoint::Accepted { value, errors, .. } => return ((!rest.lost).then(|| value.clone()), ty_first(errors, max)),
            Checkpoint::Rejected { errors, .. } => return (None, ty_first(errors, max)),
            _ => rest.step(t, cp),
        }
    }
}

/// What is to come in a parse that goes on after errors
struct TyRest<'a, 't> {
    tokens: &'t mut dyn Iterator<Item = Token<'a>>,
    /// The last token that `tokens` gave
    last: Option<Token<'a>>,
    /// Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
    pending: std::collections::VecDeque<TyInsert<'a>>,
    buf: std::collections::VecDeque<Token<'a>>,
    /// The token after a repair is not repaired again: an action may fail there, and the parser would
    /// find the same repair for ever. So this counts the tokens offered since the last repair.
    since: usize,
    /// The token being shifted is made up
    void: bool,
    /// There is no value at the end
    lost: bool,
}

fn ty_rest<'a, 't>(cp: &Checkpoint<'a>, tokens: &'t mut dyn Iterator<Item = Token<'a>>, mut last: Option<Token<'a>>) -> TyRest<'a, 't> {
    if let (None, Checkpoint::HandlingError(HandlingError { env, .. }) | Checkpoint::Shifting { after: env, .. } | Checkpoint::AboutToReduce { env, .. }) = (&last, cp) {
        last = env.lookahead.clone();
    }
    TyRest { tokens, last, pending: Default::default(), buf: Default::default(), since: 2, void: false, lost: false }
}

impl<'a> TyRest<'a, '_> {
    /// The parser after the next step. (It has neither accepted nor rejected the input)
    fn step(&mut self, t: &'static TyParseTables, cp: Checkpoint<'a>) -> Checkpoint<'a> {
        let TyRest { tokens, last, pending, buf, since, void, lost } = self;
        let mut next = || {
            let tok = tokens.next().unwrap_or_else(|| ty_end(last.as_ref()));
            *last = Some(tok.clone());
            tok
        };
        match &cp {
            Checkpoint::InputNeeded(env) => match pending.pop_front() {
                Some(TyInsert { nt: Some(nt), tok }) => {
                    // If an action failed since the repair, the stack may be another one, where the nonterminal has no place
                    let Some(to) = t.goto_opt(env.top.state, nt) else { return cp };
                    let mut e = env.clone();
                    e.top = ty_push(env, to, tok.value, tok.loc, 0, false, env.top.clone());
                    ty_decide(e)
                }
                Some(TyInsert { nt: None, tok }) => {
                    *void = *lost;
                    //@fx
                    ty_offer_plain(env, tok)
                    //@plain
                    //- ty_offer(env, tok)
                    //@end
                }
                None => {
                    *since += 1;
                    let tok = match buf.pop_front() {
                        Some(tok) => tok,
                        None => next(),
                    };
                    ty_offer(env, tok)
                }
            },
            Checkpoint::Shifting { after, .. } if *void => {
                *void = false;
                let mut e = after.clone();
                e.top = ty_push(after, e.top.state, ty_unit(), e.top.loc, 0, true, e.top.below.clone().unwrap());
                ty_decide(e)
            }
            Checkpoint::HandlingError(h) => {
                let may = !h.consume && *since >= 2 && pending.is_empty() && ty_unfit(&h.env);
                let repaired = if may && t.repair { ty_try_repair(h, true, pending, buf, &mut next) } else { None };
                if let Some(env) = repaired {
                    *since = 0;
                    return Checkpoint::InputNeeded(env);
                }
                if let Some(env) = ty_leave(h) {
                    return ty_decide(env);
                }
                if t.recovers {
                    if let Ok(r) = ty_try_recover(h) {
                        return r;
                    }
                }
                *lost = true;
                if h.consume {
                    Checkpoint::InputNeeded(ty_leave_out(&h.env))
                } else if let Some(p) = h.reduce {
                    ty_decide(ty_reduce_void(h, p))
                } else if let Some(env) = if may { ty_try_repair(h, false, pending, buf, &mut next) } else { None } {
                    *since = 0;
                    Checkpoint::InputNeeded(env)
                } else {
                    ty_recover(h)
                }
            }
            _ => cp.resume(),
        }
    }
}

/// At most `max` of the errors
fn ty_first(errors: &[SyntaxError], max: usize) -> Vec<SyntaxError> {
    errors[..errors.len().min(max)].to_vec()
}

/// The parser without the lookahead. What follows from that is not reported for some tokens
fn ty_leave_out<'a>(env: &Env<'a>) -> Env<'a> {
    let mut env = env.clone();
    env.lookahead = None;
    env.err_shifts = TY_ERR_SHIFTS;
    env
}

// ---------------- Repairs ----------------
//
// The same search as the Python runtime: costs 1 to TY_REPAIR_COST, deletions from 0 up, insertions
// depth-first (nonterminals with #[missing] first, then terminals). A repair fits if the parser takes
// the next TY_REPAIR_CHECK tokens after it. Of those of the smallest cost, the one with which it gets
// furthest in the next TY_REPAIR_TOKENS tokens is taken, or else the first. A repair whose value is kept
// (#[repair]) inserts only what has no value or a #[missing] one. The search stops after
// TY_REPAIR_BUDGET shifts and reductions, which are only simulated.

const TY_REPAIR_COST: usize = 3;
const TY_REPAIR_CHECK: usize = 3;
const TY_REPAIR_TOKENS: usize = 12;
const TY_REPAIR_BUDGET: i64 = 4000;

/// A symbol a repair inserts: a terminal (nt = None) or a nonterminal with its value (in tok).
struct TyInsert<'a> {
    nt: Option<usize>,
    tok: Token<'a>,
}

/// A frame of the search, which looks at nothing but its state
fn ty_repair_frame<'a>(state: usize, below: TyRc<TyFrame<'a>>) -> TyRc<TyFrame<'a>> {
    TyRc::new(TyFrame {
        state,
        value: ty_unit(),
        loc: NO_LOC,
        depth: 0,
        void: false,
        //@fx
        states: below.states.clone(),
        //@end
        below: Some(below),
    })
}

/// Feed a terminal on states only: 0 after a shift, 1 on accept, 2 on an error or without a budget.
fn ty_repair_step<'a>(t: &TyParseTables, mut top: TyRc<TyFrame<'a>>, kind: usize, budget: &mut i64) -> (u8, TyRc<TyFrame<'a>>) {
    loop {
        *budget -= 1;
        let code = match t.action(top.state, kind) {
            Some(c) if *budget >= 0 => c,
            _ => return (2, top),
        };
        if code == -1 {
            return (1, top);
        }
        if code >= 0 {
            return (0, ty_repair_frame(code as usize, top));
        }
        let (lhs, n, ..) = t.prods[(-code - 2) as usize];
        let mut f = top.clone();
        for _ in 0..n {
            f = f.below.clone().unwrap();
        }
        top = ty_repair_frame(t.goto(f.state, lhs), f);
    }
}

/// How many tokens are deleted, and the symbols inserted (a terminal k as k, a nonterminal n as -n - 1)
type TyEdits = (usize, Vec<i64>);

/// The stacks that a repair is tried on: one, or with #[glr] all that are alive. Nothing but states
trait TyTrial {
    type Top: Clone;
    /// Feed a terminal: 0 after a shift, 1 on accept, 2 on an error or without a budget
    fn step(&mut self, top: &Self::Top, kind: usize, budget: &mut i64) -> (u8, Self::Top);
    /// Push a nonterminal
    fn goto(&mut self, top: &Self::Top, nt: usize) -> Option<Self::Top>;
    /// What was made since a mark is no longer used
    fn mark(&self) -> usize {
        0
    }
    fn undo(&mut self, _mark: usize) {}
}

struct TyLrTrial<'t, 'a> {
    t: &'t TyParseTables,
    of: std::marker::PhantomData<TyRc<TyFrame<'a>>>,
}

impl<'a> TyTrial for TyLrTrial<'_, 'a> {
    type Top = TyRc<TyFrame<'a>>;
    fn step(&mut self, top: &Self::Top, kind: usize, budget: &mut i64) -> (u8, Self::Top) {
        ty_repair_step(self.t, top.clone(), kind, budget)
    }
    fn goto(&mut self, top: &Self::Top, nt: usize) -> Option<Self::Top> {
        self.t.goto_opt(top.state, nt).map(|to| ty_repair_frame(to, top.clone()))
    }
}

struct TyRepairSearch<'t, 'a, S: TyTrial> {
    //@fx
    t: &'t TyParseTables,
    //@end
    s: S,
    toks: &'t [Token<'a>],
    cands: Vec<i64>,
    budget: i64,
    /// The best repair so far, and the token that it gets to
    best: Option<(usize, TyEdits)>,
}

impl<S: TyTrial> TyRepairSearch<'_, '_, S> {
    //@fx
    /// The token that the parser gets to from token i, if a token is taken in any reading
    fn reach(&mut self, top: S::Top, i: usize) -> usize {
        let (t, n) = (self.t, self.toks.len());
        let mut far = i;
        if i < n {
            for k in t.readings(self.toks[i].kind) {
                far = far.max(match self.s.step(&top, k, &mut self.budget) {
                    (2, _) => i,
                    (1, _) => n,
                    (_, next) => self.reach(next, i + 1),
                });
                if far == n {
                    break;
                }
            }
        }
        far
    }

    //@end
    /// Look at a repair. True if none can be better
    fn check(&mut self, top: S::Top, d: usize, seq: &[i64]) -> bool {
        let n = self.toks.len();
        //@fx
        let i = self.reach(top, d);
        //@plain
        //- let (mut top, mut i) = (top, d);
        //- while i < n {
        //-     let (st, next) = self.s.step(&top, self.toks[i].kind, &mut self.budget);
        //-     top = next;
        //-     match st {
        //-         0 => i += 1,
        //-         1 => i = n,
        //-         _ => break,
        //-     }
        //- }
        //@end
        if i >= n.min(d + TY_REPAIR_CHECK) && self.best.as_ref().is_none_or(|b| i > b.0) {
            self.best = Some((i, (d, seq.to_vec())));
        }
        i == n
    }

    fn dfs(&mut self, top: &S::Top, n: usize, seq: &mut Vec<i64>, d: usize) -> bool {
        let mark = self.s.mark();
        if n == 0 {
            let end = self.check(top.clone(), d, seq);
            self.s.undo(mark);
            return end;
        }
        for ci in 0..self.cands.len() {
            if self.budget <= 0 {
                return true;
            }
            let c = self.cands[ci];
            let next = if c >= 0 {
                let (st, next) = self.s.step(top, c as usize, &mut self.budget);
                (st == 0).then_some(next)
            } else {
                self.budget -= 1;
                self.s.goto(top, (-c - 1) as usize)
            };
            if let Some(next) = next {
                seq.push(c);
                if self.dfs(&next, n - 1, seq, d) {
                    return true;
                }
                seq.pop();
            }
            self.s.undo(mark);
        }
        false
    }
}

/// What a repair may insert. `keep`: its value is kept
fn ty_repair_cands(t: &TyParseTables, keep: bool) -> Vec<i64> {
    let mut cands: Vec<i64> = if keep { t.repair_nts.iter().map(|&(n, _)| -(n as i64) - 1).collect() } else { vec![] };
    cands.extend((2..t.repair_terms.len()).filter(|&k| t.repair_terms[k] != -1 && !(keep && t.repair_terms[k] == -3)).map(|k| k as i64));
    cands
}

fn ty_repair_search<S: TyTrial>(t: &TyParseTables, keep: bool, stacks: S, top: &S::Top, toks: &[Token<'_>]) -> Option<TyEdits> {
    let cands = ty_repair_cands(t, keep);
    let mut s = TyRepairSearch {
        //@fx
        t,
        //@end
        s: stacks,
        toks,
        cands,
        budget: TY_REPAIR_BUDGET,
        best: None,
    };
    for cost in 1..=TY_REPAIR_COST {
        for d in 0..=cost {
            if d > 0 && (d >= toks.len() || toks[d - 1].kind == 0) {
                break;
            }
            if s.dfs(top, cost - d, &mut Vec::new(), d) {
                return s.best.map(|b| b.1);
            }
        }
        if s.best.is_some() {
            break;
        }
    }
    s.best.map(|b| b.1)
}

/// Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
/// input repairs.
fn ty_unfit(env: &Env<'_>) -> bool {
    let (t, s) = (env.tables, env.top.state);
    //@fx
    s < t.reducing && env.lookahead.is_some() && env.read != TY_UNREAD && t.action(s, env.read).is_none()
    //@plain
    //- s < t.reducing && env.lookahead.as_ref().is_some_and(|la| t.action(s, la.kind).is_none())
    //@end
}

/// Repair the error of h if possible (see _try_repair in the Python runtime). `keep`: the value is kept.
fn ty_try_repair<'a>(
    h: &HandlingError<'a>,
    keep: bool,
    pending: &mut std::collections::VecDeque<TyInsert<'a>>,
    buf: &mut std::collections::VecDeque<Token<'a>>,
    next: &mut dyn FnMut() -> Token<'a>,
) -> Option<Env<'a>> {
    let e = &h.env;
    let stacks = TyLrTrial { t: e.tables, of: std::marker::PhantomData };
    let how = ty_apply_repair(e.tables, keep, stacks, &e.top, e.lookahead.as_ref().unwrap(), pending, buf, next, e.cx)?;
    let mut c = e.clone();
    if let Some(err) = &h.error {
        c.errors = ty_add_err(c.errors.take(), ty_repaired(err, keep, &how));
    }
    c.lookahead = None;
    //@fx
    ty_unread(&mut c);
    //@end
    Some(c)
}

fn ty_repaired(err: &SyntaxError, keep: bool, how: &str) -> SyntaxError {
    if keep {
        ty_error(err.loc, ty_msg("{0} (repaired by {1})", &[&ty_said(err), how]), err.expected.clone(), err.found.clone())
    } else {
        err.clone()
    }
}

/// Look for a repair before the token `la`. If there is one, `pending` gets what it inserts, `buf` what
/// is read after that, and the result says what it does.
#[allow(clippy::too_many_arguments)]
fn ty_apply_repair<'a, S: TyTrial>(
    t: &TyParseTables,
    keep: bool,
    stacks: S,
    top: &S::Top,
    la: &Token<'a>,
    pending: &mut std::collections::VecDeque<TyInsert<'a>>,
    buf: &mut std::collections::VecDeque<Token<'a>>,
    next: &mut dyn FnMut() -> Token<'a>,
    x: TyCx<'a>,
) -> Option<String> {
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
    let (d, seq) = ty_repair_search(t, keep, stacks, top, &toks)?;
    let at = toks[d].loc.start;
    let loc = Loc { start: at, end: at };
    let mut inserted = Vec::new();
    for &c in &seq {
        if c >= 0 {
            let code = t.repair_terms[c as usize];
            let value = if code < 0 || !keep { ty_unit() } else { (t.prods[code as usize].2)(&[], &[], loc, x).ok()? };
            inserted.push(TyInsert { nt: None, tok: Token { kind: c as usize, value, loc, text: "" } });
        } else {
            let nt = (-c - 1) as usize;
            let p = t.repair_nts.iter().find(|x| x.0 == nt).unwrap().1;
            let value = (t.prods[p].2)(&[], &[], loc, x).ok()?;
            inserted.push(TyInsert { nt: Some(nt), tok: Token { kind: 0, value, loc, text: "" } });
        }
    }
    let names: Vec<String> = seq.iter().map(|&c| ty_text(if c >= 0 { t.term_names[c as usize] } else { t.nt_names[(-c - 1) as usize] })).collect();
    let deleted: Vec<String> = toks[..d].iter().map(|tok| ty_text(if tok.kind == 0 { "end of input" } else { t.term_names[tok.kind] })).collect();
    if d > 0 {
        buf.drain(..d - 1);
    } else {
        buf.push_front(la.clone());
    }
    pending.extend(inserted);
    Some(if deleted.is_empty() {
        ty_msg("inserting {0}", &[&names.join(" ")])
    } else if names.is_empty() {
        ty_msg("deleting {0}", &[&deleted.join(" ")])
    } else {
        ty_msg("replacing {0} with {1}", &[&deleted.join(" "), &names.join(" ")])
    })
}

// #if dialects
// ---------------- Other dialects ----------------
//
// After a syntax error the text is read with the tables of the other configurations of the features,
// the nearest first, until one takes all of it. What that one uses and the chosen one does not have is why the
// text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
// tokens. Every runtime does the same.

/// Conditions are numbers, 0 for what is in every dialect
struct TyDialects {
    /// The tables, and those of each configuration
    tables: &'static [&'static TyParseTables],
    by_config: &'static [usize],
    lexers: &'static [&'static TyLexTables],
    lex_by_config: &'static [usize],
    /// What needs the condition ("": nothing to call it), and its text ("": something else is to blame)
    whens: &'static [(&'static str, &'static str)],
    /// `holds[when * configs + config]`: 1 if it holds
    holds: &'static [u8],
    configs: usize,
    /// The condition of each production, and where it is in the grammar with those of its symbols
    prods: &'static [(u16, u16)],
    terms: &'static [u16],
    /// The states of the lexer that accept a skip with a condition
    skips: &'static [(u32, u16)],
    /// The configurations to try for each
    tries: &'static [&'static [u8]],
    glr: bool,
    fx: bool,
}

/// A place that needs a condition, by its number
type TyNote = (Loc, usize);

/// A piece of the text that a lexer skips: one match, or all until the lexical context that it enters is left
struct TySkip {
    /// Where it starts and ends
    start: usize,
    end: usize,
    /// The skips in it that the chosen dialect does not have
    notes: Vec<TyNote>,
}

impl TyDialects {
    fn table(&self, config: usize) -> &'static TyParseTables {
        self.tables[self.by_config[config]]
    }

    fn lexer(&self, config: usize) -> &'static TyLexTables {
        self.lexers[self.lex_by_config[config]]
    }

    fn holds(&self, when: usize, config: usize) -> bool {
        when == 0 || self.holds[when * self.configs + config] != 0
    }

    /// Whether the condition a is enough for b
    fn implies(&self, a: usize, b: usize) -> bool {
        (0..self.configs).all(|k| !self.holds(a, k) || self.holds(b, k))
    }

    /// Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there
    /// needs one too, only the stronger one counts, by the better name.
    fn note(&self, chosen: usize, notes: &mut Vec<TyNote>, at: Loc, w: usize) {
        if self.holds(w, chosen) {
            return;
        }
        for n in notes.iter_mut().filter(|n| n.0.start.offset == at.start.offset) {
            let (enough, needed) = (self.implies(n.1, w), self.implies(w, n.1));
            if needed && (!enough || !self.whens[w].0.is_empty()) {
                n.1 = w;
            }
            if enough || needed {
                return;
            }
        }
        notes.push((at, w));
    }

    /// What the lexer skips in the text
    fn skips(&self, chosen: usize, l: &TyLexTables, data: &[u8]) -> Vec<TySkip> {
        let mut out = Vec::new();
        let mut far = TyFar { states: Vec::new(), end: 0 };
        let mut pos = START_POS;
        let mut piece: Option<TySkip> = None;
        //@if contexts
        // The lexical contexts that were entered; how many there are around the piece, and around the last noted
        // skip while its context lasts
        let mut stack: Vec<usize> = Vec::new();
        let (mut around, mut noted) = (0, None);
        //@end
        while pos.offset < data.len() {
            //@if contexts
            let mut state = l.starts[stack.last().copied().unwrap_or(0)];
            let (n, _) = far.longest_match(l, state, data, pos.offset);
            //@else
            //@- let mut state = l.start;
            //@- let (n, _) = far.longest_match(l, data, pos.offset);
            //@end
            let end = ty_advance(data, pos, n.max(1));
            for &b in &data[pos.offset..pos.offset + n] {
                state = l.step(state, b);
            }
            let code = if n == 0 { 0 } else { l.accept.at(state) };
            //@if contexts
            let depth = stack.len();
            let (kind, _, step) = if code < l.special_from { (code, 0, 0) } else { l.special[code - l.special_from] };
            match step {
                0 => {}
                1 => drop(stack.pop()),
                step => stack.push(step - 2),
            }
            //@else
            //@- let kind = code;
            //@end
            //@if kept
            let skip = kind == 1 || kind >= l.kinds;
            //@else
            //@- let skip = kind == 1;
            //@end
            if !skip {
                piece = None;
                //@if contexts
                noted = None;
                //@end
                pos = end;
                continue;
            }
            //@if contexts
            if piece.is_none() {
                around = depth;
            }
            //@end
            let p = piece.get_or_insert(TySkip { start: pos.offset, end: 0, notes: Vec::new() });
            p.end = end.offset;
            //@if contexts
            let quiet = noted.is_some();
            //@else
            //@- let quiet = false;
            //@end
            if let Some(&(_, w)) = self.skips.iter().find(|x| !quiet && x.0 as usize == state) {
                if !self.holds(w as usize, chosen) {
                    p.notes.push((Loc { start: pos, end }, w as usize));
                    //@if contexts
                    noted = Some(depth);
                    //@end
                }
            }
            //@if contexts
            noted = noted.filter(|&n| stack.len() > n);
            if stack.len() <= around {
                out.extend(piece.take());
            }
            //@else
            //@- out.extend(piece.take());
            //@end
            pos = end;
        }
        out
    }

    /// Add the skips of the text as another dialect that the chosen one does not have, unless it skips the same text
    fn note_skips(&self, chosen: usize, other: usize, text: &str, notes: &mut Vec<TyNote>) {
        let (mine, theirs) = (self.lexer(chosen), self.lexer(other));
        if self.skips.is_empty() || std::ptr::eq(mine, theirs) {
            return;
        }
        let mut theirs = self.skips(chosen, theirs, text.as_bytes());
        theirs.retain(|p| !p.notes.is_empty());
        if theirs.is_empty() {
            return;
        }
        let mut mine = self.skips(chosen, mine, text.as_bytes()).into_iter();
        // What the chosen dialect skips without a token between
        let (mut start, mut end) = (0, 0);
        for p in theirs {
            while end < p.end {
                let Some(q) = mine.next() else { break };
                if q.start != end {
                    start = q.start;
                }
                end = q.end;
            }
            if start > p.start || end < p.end {
                notes.extend(p.notes);
            }
        }
    }
}

/// A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1, and the
/// tokens from `first` to `end` that it stands for
#[derive(Clone, Copy)]
struct TySpan {
    sym: i64,
    first: usize,
    end: usize,
    /// How many phrases were found up to its end: of those, the last ones are in it
    upto: usize,
}

/// A phrase of a production that the chosen dialect does not have
struct TyPhrase {
    prod: usize,
    span: TySpan,
    parts: Vec<TySpan>,
    /// The first phrase in it
    from: usize,
}

/// The text read as another dialect, against the tables of the chosen one
struct TyReading<'d> {
    d: &'d TyDialects,
    chosen: usize,
    t: &'static TyParseTables,
    tokens: Vec<(usize, Loc)>,
    /// Inner ones and those further left first
    phrases: Vec<TyPhrase>,
    /// The symbols on the stack of the other dialect
    symbols: Vec<TySpan>,
    /// Stacks of states: each state with the index of the one below it, the bottom with its own
    stacks: Vec<(usize, usize)>,
    /// For each nonterminal, once it is known, a state that can go on after it and the one that this leads to.
    /// What a phrase can be does not depend on the state
    starts: Vec<Option<Option<(usize, usize)>>>,
    /// Of each phrase: 1 once it was explained, 2 with a token
    explained: Vec<u8>,
    /// How many parts were read, at most TY_MAX_READS
    reads: usize,
}

/// The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read
const TY_MAX_READS: usize = 1000;

/// Read the text as the dialect `other` from the start state, and note what the chosen one does not have.
/// None if it is an error there too.
fn ty_try<'a>(d: &TyDialects, chosen: usize, other: usize, state: usize, text: &'a str, x: TyCx<'a>) -> Option<Vec<TyNote>> {
    let (t, l) = (d.table(other), d.lexer(other));
    let mut r = TyReading::new(d, chosen);
    let mut stack = vec![state];
    for tok in ty_lexer_new(l, text, x) {
        if tok.kind == 1 {
            return None;
        }
        let at = r.tokens.len();
        r.tokens.push((tok.kind, tok.loc));
        loop {
            let code = t.action(stack[stack.len() - 1], tok.kind)?;
            if code == -1 {
                let mut notes = r.notes(state, at);
                d.note_skips(chosen, other, text, &mut notes);
                return Some(notes);
            }
            if code >= 0 {
                stack.push(code as usize);
                r.shift(tok.kind);
                break;
            }
            let prod = (-code - 2) as usize;
            let (lhs, n) = (t.prods[prod].0, t.prods[prod].1);
            r.reduce(prod, lhs, n, at);
            stack.truncate(stack.len() - n);
            stack.push(t.goto(stack[stack.len() - 1], lhs));
        }
    }
    None
}

//@fx
/// `ty_try` with effects. The actions run, since what a token is may depend on them, and an error of one is an error.
fn ty_fx_try<'a>(d: &TyDialects, chosen: usize, other: usize, state: usize, text: &'a str, max_depth: usize, x: TyCx<'a>, states: TyStates<'a>) -> Option<Vec<TyNote>> {
    let (t, l) = (d.table(other), d.lexer(other));
    let mut r = TyReading::new(d, chosen);
    let mut tokens = ty_lexer_new(l, text, x);
    let mut cp = ty_start(t, state, x, states).with_max_depth(max_depth);
    loop {
        cp = match &cp {
            Checkpoint::InputNeeded(env) => {
                let tok = tokens.next()?;
                if tok.kind == 1 {
                    return None;
                }
                r.tokens.push((tok.kind, tok.loc));
                ty_offer(env, tok)
            }
            Checkpoint::Shifting { before, .. } => {
                r.tokens.last_mut()?.0 = before.read;
                r.shift(before.read);
                cp.resume()
            }
            Checkpoint::AboutToReduce { env, production } => {
                let at = r.tokens.len() - env.lookahead.is_some() as usize;
                r.reduce(*production, t.prods[*production].0, t.prods[*production].1, at);
                cp.resume()
            }
            Checkpoint::Accepted { .. } => {
                let last = r.tokens.len() - 1;
                let mut notes = r.notes(state, last);
                d.note_skips(chosen, other, text, &mut notes);
                return Some(notes);
            }
            Checkpoint::HandlingError(_) | Checkpoint::Rejected { .. } => return None,
        };
    }
}
//@end

impl<'d> TyReading<'d> {
    fn new(d: &'d TyDialects, chosen: usize) -> Self {
        let t = d.table(chosen);
        TyReading { d, chosen, t, tokens: vec![], phrases: vec![], symbols: vec![], stacks: vec![], starts: vec![None; t.nt_names.len()], explained: vec![], reads: 0 }
    }

    /// The other dialect reads the last token, as this terminal
    fn shift(&mut self, kind: usize) {
        let end = self.tokens.len();
        self.symbols.push(TySpan { sym: kind as i64, first: end - 1, end, upto: self.phrases.len() });
    }

    /// The other dialect reads the last n symbols as the nonterminal, before the token `at`
    fn reduce(&mut self, prod: usize, lhs: usize, n: usize, at: usize) {
        let parts = self.symbols.split_off(self.symbols.len() - n);
        let mut span = TySpan { sym: -(lhs as i64) - 1, first: parts.first().map_or(at, |s| s.first), end: at, upto: self.phrases.len() };
        if !self.d.holds(self.d.prods[prod].1 as usize, self.chosen) {
            span.upto += 1;
            self.phrases.push(TyPhrase { prod, span, parts, from: self.symbols.last().map_or(0, |s| s.upto) });
        }
        self.symbols.push(span);
    }

    /// What the chosen dialect does not have, at most TY_MAX_ERRORS. `end`: the number of tokens before the end
    /// of input
    fn notes(&mut self, state: usize, end: usize) -> Vec<TyNote> {
        let mut notes = Vec::new();
        // Phrases that the chosen dialect does not have, the first one last, each with the token where it fails (None:
        // its condition says nothing)
        let mut todo = self.read(state, None, TySpan { sym: 0, first: 0, end, upto: self.phrases.len() }, 0);
        todo.reverse();
        self.explained = vec![0; self.phrases.len()];
        while let Some((k, at)) = todo.pop() {
            if notes.len() >= TY_MAX_ERRORS {
                break;
            }
            // (One that contains it may have it too)
            let how = 1 + at.is_some() as u8;
            if self.explained[k] >= how {
                continue;
            }
            self.explained[k] = how;
            let TyPhrase { prod, span, mut from, .. } = self.phrases[k];
            if let Some(i) = at {
                let loc = if span.first <= i && i < span.end { self.tokens[i].1 } else { self.loc(span) };
                self.d.note(self.chosen, &mut notes, loc, self.d.prods[prod].0 as usize);
            }
            let mut inner = Vec::new();
            for part in self.phrases[k].parts.clone() {
                if part.sym >= 0 {
                    self.d.note(self.chosen, &mut notes, self.loc(part), self.d.terms[part.sym as usize] as usize);
                } else if let Some((state, goal)) = self.start((-part.sym - 1) as usize) {
                    inner.extend(self.read(state, Some(goal), part, from));
                } else {
                    // The chosen dialect does not have the nonterminal at all. So its productions are not what is
                    // missing, but for the one with the token
                    inner.push((part.upto - 1, at.filter(|&i| part.first <= i && i < part.end)));
                }
                from = part.upto;
            }
            todo.extend(inner.into_iter().rev());
        }
        notes
    }

    fn start(&mut self, nt: usize) -> Option<(usize, usize)> {
        let t = self.t;
        *self.starts[nt].get_or_insert_with(|| (0..t.goto_base.len()).find_map(|s| Some((s, t.goto_opt(s, nt)?))))
    }

    fn loc(&self, s: TySpan) -> Loc {
        let start = self.tokens[s.first].1.start;
        Loc { start, end: if s.end > s.first { self.tokens[s.end - 1].1.end } else { start } }
    }

    /// Read the tokens of the span as the chosen dialect does, from the state, up to `goal` (None: the whole text).
    /// Where that fails, a phrase of the other dialect is why, which counts as read then. Gives these, each with the
    /// token. `from`: the first phrase in the span.
    fn read(&mut self, state: usize, goal: Option<usize>, span: TySpan, mut from: usize) -> Vec<(usize, Option<usize>)> {
        let mut found = Vec::new();
        self.reads += 1;
        if self.reads > TY_MAX_READS {
            return found;
        }
        self.stacks.clear();
        self.stacks.push((state, 0));
        // The stack before each token
        let mut before = vec![0; span.end - span.first + 1];
        let mut i = span.first;
        while found.len() < TY_MAX_ERRORS {
            let (top, kind) = (before[i - span.first], self.tokens[i].0);
            if i < span.end {
                if let Some(top) = self.take(top, kind as i64, kind) {
                    i += 1;
                    before[i - span.first] = top;
                    continue;
                }
            } else if match goal {
                Some(goal) => self.ends(top, goal, kind),
                None => self.take(top, 0, 0).is_some(),
            } {
                break;
            }
            // The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token
            // that it does not have must be in the phrase
            let new = i < span.end && !self.d.holds(self.d.terms[kind] as usize, self.chosen);
            let why = (from..span.upto).find_map(|k| {
                let p = self.phrases[k].span;
                if p.first > i || p.end < i || p.end == i && new {
                    return None;
                }
                Some((k, self.take(before[p.first - span.first], p.sym, self.tokens[p.first].0)?))
            });
            // (None: only precedences differ)
            let Some((k, top)) = why else { break };
            found.push((k, Some(i)));
            from = k + 1;
            i = self.phrases[k].span.end;
            before[i - span.first] = top;
        }
        found
    }

    /// The stack after the symbol, or None if it does not fit. `next`: the terminal that causes the reductions
    /// before a nonterminal
    fn take(&mut self, mut top: usize, sym: i64, next: usize) -> Option<usize> {
        for _ in 0..TY_TRIAL_STEPS {
            let state = self.stacks[top].0;
            let to = if sym < 0 { self.t.goto_opt(state, (-sym - 1) as usize) } else { None };
            let code = self.t.action(state, next);
            if sym >= 0 && code == Some(-1) {
                return Some(top);
            }
            let to = to.or(code.filter(|&c| sym >= 0 && c >= 0).map(|c| c as usize));
            if let Some(to) = to {
                self.stacks.push((to, top));
                return Some(self.stacks.len() - 1);
            }
            if sym >= 0 && code.is_none() {
                return None;
            }
            top = self.reduced(top, code)?;
        }
        None
    }

    /// Whether what is on the stack is a phrase that leads to the state `goal`
    fn ends(&mut self, mut top: usize, goal: usize, next: usize) -> bool {
        for _ in 0..TY_TRIAL_STEPS {
            let (state, below) = self.stacks[top];
            if state == goal && below == 0 && top != 0 {
                return true;
            }
            let code = self.t.action(state, next);
            let Some(to) = self.reduced(top, code) else { return false };
            top = to;
        }
        false
    }

    /// The stack after a reduction: by the code, if it is one, else by the production that the state reduces by
    /// most often (what follows a phrase may not be possible where it is read here). None if there is none, or not
    /// on this stack.
    fn reduced(&mut self, mut top: usize, code: Option<i32>) -> Option<usize> {
        let state = self.stacks[top].0;
        let prod = match code {
            Some(code) if code <= -2 => (-code - 2) as usize,
            _ => self.t.actions(state).any(|(_, c)| c <= -2).then(|| self.t.act_default.at(state))?,
        };
        let (lhs, n, ..) = self.t.prods[prod];
        for _ in 0..n {
            if top == 0 {
                return None;
            }
            top = self.stacks[top].1;
        }
        let to = self.t.goto_opt(self.stacks[top].0, lhs)?;
        self.stacks.push((to, top));
        Some(self.stacks.len() - 1)
    }
}

/// The nearest dialect that takes the text, and why the chosen one does not, in the order of the text (at most
/// TY_MAX_ERRORS): the first with reasons, else the first (only precedences may differ). None if there is none.
//@fx
fn ty_dialect<'a>(d: &TyDialects, chosen: usize, state: usize, text: &'a str, limit: usize, max_depth: usize, x: TyCx<'a>, states: TyStates<'a>) -> Option<(usize, Vec<SyntaxError>)> {
//@plain
//- fn ty_dialect<'a>(d: &TyDialects, chosen: usize, state: usize, text: &'a str, limit: usize, max_depth: usize, x: TyCx<'a>) -> Option<(usize, Vec<SyntaxError>)> {
//@end
    let mut first = None;
    for &other in d.tries[chosen] {
        let other = other as usize;
        let notes = match d.glr {
            true => ty_glr_try(d, chosen, other, state, text, limit, max_depth, x),
            //@fx
            false if d.fx => ty_fx_try(d, chosen, other, state, text, max_depth, x, states.clone()),
            //@end
            false => ty_try(d, chosen, other, state, text, x),
        };
        let Some(mut notes) = notes else { continue };
        if notes.is_empty() {
            first.get_or_insert(other);
            continue;
        }
        notes.sort_by_key(|n| n.0.start.offset);
        notes.truncate(TY_MAX_ERRORS);
        let say = |(loc, w): TyNote| {
            let (what, when) = d.whens[w];
            let message = if what.is_empty() { ty_msg("requires {0}", &[&ty_text(when)]) } else { ty_msg("{0} requires {1}", &[&ty_text(what), &ty_text(when)]) };
            ty_error(loc, message, vec![], String::new())
        };
        return Some((other, notes.into_iter().map(say).collect()));
    }
    first.map(|other| (other, vec![]))
}

/// The reports of a lenient parse: why the chosen dialect does not take the text, or if that is not known, its errors
fn ty_reasons(errors: Vec<SyntaxError>, why: Vec<SyntaxError>) -> Vec<SyntaxError> {
    if why.is_empty() { errors.into_iter().filter(|e| !e.found.is_empty()).collect() } else { why }
}

/// The error as one that an action could make
fn ty_unfailed(e: SyntaxError) -> ActionError {
    ty_fail(&ty_said(&e), e.loc)
}

/// Whether to look for a dialect: there is an error that no action made
fn ty_misread(errors: &[SyntaxError]) -> bool {
    errors.iter().any(|e| !e.found.is_empty())
}

/// The errors with `why`, if there is any, in place of those of the grammar, at most `max`
fn ty_requires(errors: Vec<SyntaxError>, why: Vec<SyntaxError>, max: usize) -> Vec<SyntaxError> {
    if why.is_empty() {
        return errors;
    }
    let mut all: Vec<SyntaxError> = why.into_iter().chain(errors.into_iter().filter(|e| e.found.is_empty())).collect();
    all.sort_by_key(|e| e.loc.start.offset);
    all.truncate(if max == 0 { TY_MAX_ERRORS } else { max });
    all
}
// #end

// ---------------- GLR ----------------
//
// A graph-structured stack; reductions are recorded as derivations and evaluated after the parse,
// once ambiguities are resolved. See the Python runtime: every language runs the same algorithm.
// Nodes, edges and derivations live in vectors and refer to each other by index.

/// The work of the parser is limited: it makes at most this many reductions for each token it has
/// read, and for TY_GLR_TOKENS more. (Input that is hardly ambiguous takes 1 to 20 per token.)
const TY_GLR_LIMIT: usize = 200;
const TY_GLR_TOKENS: u64 = 1000;

struct TyGNode {
    state: usize,
    end: Pos,
    edges: Vec<usize>,
    /// The last edge that leads here
    up: Option<usize>,
}

struct TyGDeriv {
    prod: usize,
    kids: Vec<usize>,
    end: Pos,
}

struct TyGEdge<'a> {
    from: usize,
    to: usize,
    /// The edge before this one that leads to the same node
    up: Option<usize>,
    leaf: Option<Token<'a>>,
    derivs: Vec<TyGDeriv>,
    /// Number of #[prefer] productions in the best reading (-1: not computed yet)
    score: i64,
    /// The first of the best readings, and how many there are
    best: usize,
    ties: usize,
    /// With its location, and how deep it is nested
    value: Option<(TyV<'a>, Loc, u32)>,
    /// There is no value: it has a token made up to find more errors, or its action failed
    void: bool,
}

struct TyGss<'a> {
    nodes: Vec<TyGNode>,
    edges: Vec<TyGEdge<'a>>,
}

impl<'a> TyGss<'a> {
    fn node(&mut self, state: usize, end: Pos) -> usize {
        self.nodes.push(TyGNode { state, end, edges: vec![], up: None });
        self.nodes.len() - 1
    }

    fn edge(&mut self, from: usize, to: usize, leaf: Option<Token<'a>>, derivs: Vec<TyGDeriv>) -> usize {
        let e = self.edges.len();
        let up = self.nodes[to].up.replace(e);
        self.edges.push(TyGEdge { from, to, up, leaf, derivs, score: -1, best: 0, ties: 0, value: None, void: false });
        self.nodes[from].edges.push(e);
        e
    }

    /// Take back the nodes and edges made since there were `edges` edges
    fn undo(&mut self, edges: usize) {
        while self.edges.len() > edges {
            let e = self.edges.pop().unwrap();
            self.nodes[e.to].up = e.up;
            // Edges are only added to nodes made with them or before them
            self.nodes.truncate(if self.nodes[e.from].edges[0] == self.edges.len() { e.from } else { self.nodes.len() });
        }
    }
}

fn ty_glr_actions(t: &TyParseTables, state: usize, kind: usize) -> impl Iterator<Item = i32> {
    let code = t.action(state, kind);
    let extra: &'static [i32] = match code {
        Some(_) => t.extra.binary_search_by_key(&(state, kind), |&(k, _)| k).map_or(&[], |i| t.extra[i].1),
        None => &[],
    };
    code.into_iter().chain(extra.iter().copied())
}

/// A reduction to do: every path from node `n`, or with `via` those through that edge, of edges
/// older than `bound`. So each path is found once, by its newest edge.
struct TyGItem {
    n: usize,
    prod: usize,
    via: Option<usize>,
    bound: usize,
}

struct TyGWalk<'g, 'a> {
    g: &'g TyGss<'a>,
    /// The edges made at this token that lead to a node of this token (readings of nothing)
    empty: &'g [usize],
    via: usize,
    bound: usize,
    kids: Vec<usize>,
    /// The node each path ends at, and its edges left to right
    out: Vec<(usize, Vec<usize>)>,
    work: u64,
    max: u64,
}

impl TyGWalk<'_, '_> {
    /// Every path of `k` edges down from `node`, in edge order; `used`: `via` is on it already.
    fn walk(&mut self, node: usize, k: usize, used: bool) {
        if k == 0 {
            if used {
                self.work += 1;
                self.out.push((node, self.kids.iter().rev().copied().collect()));
            }
            return;
        }
        let g = self.g;
        if used {
            for &e in &g.nodes[node].edges {
                if e >= self.bound || self.work > self.max {
                    break;
                }
                self.step(e, k, true);
            }
            return;
        }
        // Only an edge made at this token leads to a node that `via` may start from
        for &e in self.empty {
            if e >= self.via || self.work > self.max {
                break;
            }
            if g.edges[e].from == node {
                self.step(e, k, false);
            }
        }
        if g.edges[self.via].from == node {
            self.step(self.via, k, true);
        }
    }

    fn step(&mut self, e: usize, k: usize, used: bool) {
        self.kids.push(e);
        self.walk(self.g.edges[e].to, k - 1, used);
        self.kids.pop();
    }
}

/// The reductions that a terminal causes: how far they are, how many there may be, and lists that are
/// only used during them
struct TyGWork {
    work: u64,
    max: u64,
    queue: Vec<TyGItem>,
    empty: Vec<usize>,
    // #if trace
    /// The reductions in their order: an edge, and which of its readings
    made: Vec<(usize, usize)>,
    // #end
}

impl TyGWork {
    fn new(max: u64) -> Self {
        TyGWork {
            work: 0,
            max,
            queue: vec![],
            empty: vec![],
            // #if trace
            made: vec![],
            // #end
        }
    }
}

// #if trace
/// What the GLR parser does, for `polypact run --trace`. What it only tries is not told, nor the reductions before an error,
/// which it takes back
enum TyGlrEvent<'s, 'a> {
    Start,
    Read(&'s Token<'a>),
    /// A symbol that a repair made up
    Insert(&'static str),
    /// The reductions that terminal `kind` caused, as in TyGWork
    Reduced(usize, &'s [(usize, usize)]),
    /// A symbol was pushed. The frontier is that after it. None: one that a repair made up, by a nonterminal
    Pushed(Option<usize>),
    /// None: it is not reported
    Error(Option<&'s SyntaxError>),
    /// What a repair does, and whether the value is kept
    Repair(&'s str, bool),
    /// It went back to the frontier
    Recover,
    /// The token is left out
    Skip,
    /// The input was read as the edge, whose readings have scores. The first one of the best does, if true
    Done(usize, bool),
}
// #end

/// Make every reduction that terminal `kind` allows on the stacks that end in the nodes `frontier`, and add
/// the nodes they lead to. False if there are too many.
fn ty_glr_reduce(t: &TyParseTables, g: &mut TyGss<'_>, frontier: &mut Vec<usize>, kind: usize, w: &mut TyGWork) -> bool {
    let live = frontier.len();
    // #if trace
    w.made.clear();
    // #end
    let TyGWork {
        work,
        max,
        queue,
        empty,
        // #if trace
        made,
        // #end
    } = w;
    // What is older than this token
    let (old_nodes, old_edges) = (frontier[0], g.edges.len());
    let end = g.nodes[old_nodes].end;
    queue.clear();
    empty.clear();
    for &n in frontier.iter() {
        for code in ty_glr_actions(t, g.nodes[n].state, kind) {
            if code <= -2 {
                queue.push(TyGItem { n, prod: (-code - 2) as usize, via: None, bound: old_edges });
            }
        }
    }
    let mut qi = 0;
    while qi < queue.len() {
        let TyGItem { n, prod, via, bound } = queue[qi];
        qi += 1;
        let (lhs, size, ..) = t.prods[prod];
        let mut walk = TyGWalk { g, empty, via: via.unwrap_or(0), bound, kids: Vec::with_capacity(size), out: vec![], work: *work, max: *max };
        walk.walk(n, size, via.is_none());
        *work = walk.work;
        let paths = walk.out;
        if *work > *max {
            return false;
        }
        for (pred, kids) in paths {
            let s2 = t.goto(g.nodes[pred].state, lhs);
            let d = TyGDeriv { prod, kids, end: g.nodes[pred].end };
            // Not one of the first: if a repair inserted a nonterminal, that is a phrase of its own
            let Some(m) = frontier[live..].iter().copied().find(|&x| g.nodes[x].state == s2) else {
                let m = g.node(s2, end);
                let e = g.edge(m, pred, None, vec![d]);
                // #if trace
                made.push((e, 0));
                // #end
                if pred >= old_nodes {
                    empty.push(e);
                }
                frontier.push(m);
                for code in ty_glr_actions(t, s2, kind) {
                    if code <= -2 {
                        queue.push(TyGItem { n: m, prod: (-code - 2) as usize, via: None, bound: e + 1 });
                    }
                }
                continue;
            };
            let mut old = g.nodes[pred].up.filter(|&e| e >= old_edges);
            while let Some(e) = old {
                if g.edges[e].from == m {
                    break;
                }
                old = g.edges[e].up.filter(|&e| e >= old_edges);
            }
            if let Some(old) = old {
                // Another reading of the same symbol over the same input
                g.edges[old].derivs.push(d);
                // #if trace
                made.push((old, g.edges[old].derivs.len() - 1));
                // #end
                continue;
            }
            let e = g.edge(m, pred, None, vec![d]);
            // #if trace
            made.push((e, 0));
            // #end
            // Paths through the new edge may allow reductions already done elsewhere: from its
            // node, and from those that readings of nothing lead there from
            for &xn in frontier.iter() {
                if xn != m && empty.is_empty() {
                    continue;
                }
                for code in ty_glr_actions(t, g.nodes[xn].state, kind) {
                    if code <= -2 && t.prods[(-code - 2) as usize].1 > 0 {
                        queue.push(TyGItem { n: xn, prod: (-code - 2) as usize, via: Some(e), bound: e + 1 });
                    }
                }
            }
            if pred >= old_nodes {
                empty.push(e);
            }
        }
    }
    true
}

/// Push a symbol on the stacks: `to` has the states that it leads to from a state. The result is the
/// nodes there, whose numbers follow each other, or none if no stack takes the symbol.
fn ty_glr_push<'a, I: Iterator<Item = usize>>(g: &mut TyGss<'a>, frontier: &[usize], to: impl Fn(usize) -> I, leaf: Option<&Token<'a>>, end: Pos) -> Vec<usize> {
    let mut next: Vec<usize> = Vec::new();
    for &n in frontier {
        for s in to(g.nodes[n].state) {
            let m = match next.iter().copied().find(|&x| g.nodes[x].state == s) {
                Some(m) => m,
                None => {
                    next.push(g.node(s, end));
                    next[next.len() - 1]
                }
            };
            g.edge(m, n, leaf.cloned(), vec![]);
        }
    }
    next
}

/// The state that an action shifts to
fn ty_glr_shift(code: i32) -> Option<usize> {
    usize::try_from(code).ok()
}

/// The stacks for a repair, in the graph itself: what is tried is taken back
struct TyGlrTrial<'t, 'a> {
    t: &'t TyParseTables,
    g: &'t mut TyGss<'a>,
}

impl TyTrial for TyGlrTrial<'_, '_> {
    /// The nodes that the stacks end in
    type Top = Vec<usize>;
    fn step(&mut self, top: &Self::Top, kind: usize, budget: &mut i64) -> (u8, Self::Top) {
        *budget -= 1;
        if *budget < 0 {
            return (2, vec![]);
        }
        let mut w = TyGWork::new(*budget as u64);
        let mut all = top.clone();
        let done = ty_glr_reduce(self.t, self.g, &mut all, kind, &mut w);
        *budget -= w.work as i64;
        if !done {
            return (2, vec![]);
        }
        if all.iter().any(|&n| ty_glr_actions(self.t, self.g.nodes[n].state, kind).any(|c| c == -1)) {
            return (1, all);
        }
        let next = ty_glr_push(self.g, &all, |s| ty_glr_actions(self.t, s, kind).filter_map(ty_glr_shift), None, NO_LOC.end);
        (if next.is_empty() { 2 } else { 0 }, next)
    }
    fn goto(&mut self, top: &Self::Top, nt: usize) -> Option<Self::Top> {
        let next = ty_glr_push(self.g, top, |s| self.t.goto_opt(s, nt).into_iter(), None, NO_LOC.end);
        (!next.is_empty()).then_some(next)
    }
    fn mark(&self) -> usize {
        self.g.edges.len()
    }
    fn undo(&mut self, mark: usize) {
        self.g.undo(mark);
    }
}

/// Whether a stack that ends in one of the nodes `from` takes terminal `kind`. None if this takes more
/// than `steps` reductions, which are taken from it.
fn ty_glr_takes(t: &TyParseTables, g: &mut TyGss<'_>, from: &[usize], kind: usize, steps: &mut u64) -> Option<bool> {
    let mark = g.edges.len();
    let mut all = from.to_vec();
    let mut w = TyGWork::new(*steps);
    let done = ty_glr_reduce(t, g, &mut all, kind, &mut w);
    *steps = steps.saturating_sub(w.work);
    let takes = done.then(|| all.iter().any(|&n| ty_glr_actions(t, g.nodes[n].state, kind).any(|c| c >= -1)));
    g.undo(mark);
    takes
}

/// The first `live` nodes of the frontier are those before the reductions that the token caused:
/// what they take is expected. What was just read is that of the first stack that died.
fn ty_glr_syntax_error(t: &TyParseTables, g: &mut TyGss<'_>, frontier: &[usize], live: usize, tok: &Token<'_>) -> SyntaxError {
    let kind = tok.kind;
    let mut dead: Vec<usize> = frontier.iter().copied().filter(|&n| ty_glr_actions(t, g.nodes[n].state, kind).next().is_none()).collect();
    if dead.is_empty() {
        dead = frontier.to_vec();
    }
    let s = g.nodes[dead[0]].state;
    let found = if kind == 0 { "end of input".to_string() } else { t.term_names[kind].to_string() };
    let takes = |g: &mut TyGss<'_>, k| ty_glr_takes(t, g, &frontier[..live], k, &mut (TY_TRIAL_STEPS as u64)) != Some(false);
    let kinds: Vec<usize> = (0..t.term_names.len()).filter(|&k| k != 1 && takes(g, k)).collect();
    let expected: Vec<String> = kinds.iter().map(|&k| t.term_names[k].to_string()).collect();
    let at: Vec<usize> = dead[..1].iter().chain(frontier).map(|&n| g.nodes[n].state).collect();
    let (desc, _) = ty_describe(t, &at, &kinds, &kinds);
    ty_error(tok.loc, ty_unexpected(&desc, t.error(s).ctx, &ty_text(&found)), expected, found)
}

fn ty_glr_span(g: &TyGss<'_>, e: usize) -> Loc {
    let mut last = e;
    let end = loop {
        if let Some(tok) = &g.edges[last].leaf {
            break tok.loc.end;
        }
        let d = &g.edges[last].derivs[0];
        match d.kids.last() {
            Some(&k) => last = k,
            None => break d.end,
        }
    };
    // The first token that is not empty
    let mut todo = vec![e];
    while let Some(e) = todo.pop() {
        match &g.edges[e].leaf {
            Some(tok) if tok.loc.start != tok.loc.end => return Loc { start: tok.loc.start, end },
            Some(_) => {}
            None => todo.extend(g.edges[e].derivs[0].kids.iter().rev()),
        }
    }
    Loc { start: end, end }
}

/// Find the best readings of every edge below `root`, and score it by them: the number of
/// #[prefer] productions they contain. The highest score is the best.
fn ty_glr_scores(t: &TyParseTables, g: &mut TyGss<'_>, root: usize) {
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
        let (mut score, mut best, mut ties) = (-1, 0, 0);
        for (i, d) in g.edges[e].derivs.iter().enumerate() {
            let s = t.prefer[d.prod] as i64 + d.kids.iter().map(|&k| g.edges[k].score).sum::<i64>();
            if s > score {
                (score, best, ties) = (s, i, 0);
            }
            ties += (s == score) as usize;
        }
        let edge = &mut g.edges[e];
        (edge.score, edge.best, edge.ties) = (score, best, ties);
    }
}

/// Gets what the chosen readings are made of: the tokens (true) and productions (false)
type TySeen<'s> = &'s mut dyn FnMut(bool, usize, Loc);

/// Run the actions of the chosen readings, children first and left to right. What has no value because
/// of an error is void, and so is what it is a part of, whose action does not run. If only what these
/// readings are made of is asked for (`seen`), that an action fails is no error.
fn ty_glr_eval<'a>(t: &TyParseTables, g: &mut TyGss<'a>, root: usize, errors: &mut Vec<SyntaxError>, max: usize, max_depth: u32, x: TyCx<'a>, mut seen: Option<TySeen<'_>>) -> Option<TyV<'a>> {
    // After a syntax error, only the input as repaired may be ambiguous: the first reading does
    let first = !errors.is_empty();
    ty_glr_scores(t, g, root);
    let mut stack = vec![root];
    while let Some(&e) = stack.last() {
        let edge = &g.edges[e];
        if edge.value.is_some() {
            stack.pop();
            continue;
        }
        if let Some(tok) = &edge.leaf {
            if let Some(seen) = &mut seen {
                seen(true, tok.kind, tok.loc);
            }
            g.edges[e].value = Some((tok.value.clone(), tok.loc, 0));
            stack.pop();
            continue;
        }
        let d = &edge.derivs[edge.best];
        let result = if edge.ties > 1 && !first {
            let name = t.nt_names[t.prods[d.prod].0];
            let loc = ty_glr_span(g, e);
            // (The names of symbols that are no words are in backquotes)
            let message = ty_msg("ambiguous input: {0} ways to read this as {1}", &[&edge.ties.to_string(), &ty_text(name)]);
            Err((ty_error(loc, message, vec![], String::new()), loc))
        } else {
            let pending: Vec<usize> = d.kids.iter().rev().copied().filter(|&k| g.edges[k].value.is_none()).collect();
            if !pending.is_empty() {
                stack.extend(pending);
                continue;
            }
            let vals: Vec<TyV<'a>> = d.kids.iter().map(|&k| g.edges[k].value.as_ref().unwrap().0.clone()).collect();
            let locs: Vec<Loc> = d.kids.iter().map(|&k| g.edges[k].value.as_ref().unwrap().1).collect();
            let loc = if locs.is_empty() { Loc { start: d.end, end: d.end } } else { ty_covered(&locs) };
            if let Some(seen) = &mut seen {
                seen(false, d.prod, loc);
            }
            if d.kids.iter().any(|&k| g.edges[k].void) {
                Ok((None, loc, 0))
            } else {
                let (_, _, fun, nesting) = t.prods[d.prod];
                let depth = ty_depth(nesting, d.kids.len(), |i| g.edges[d.kids[i]].value.as_ref().unwrap().2);
                match if depth > max_depth { Err(ty_nested_too_deep(max_depth, loc)) } else { fun(&vals, &locs, loc, x) } {
                    Ok(v) => Ok((Some(v), loc, depth)),
                    Err(_) if seen.is_some() => Ok((None, loc, 0)),
                    Err(e) => Err((ty_action_error(e), loc)),
                }
            }
        };
        let (value, loc, depth) = result.unwrap_or_else(|(error, loc)| {
            errors.push(error);
            (None, loc, 0)
        });
        if errors.len() >= max {
            return None;
        }
        let edge = &mut g.edges[e];
        edge.void = value.is_none();
        edge.value = Some((value.unwrap_or_else(ty_unit), loc, depth));
        stack.pop();
    }
    let root = &mut g.edges[root];
    if root.void { None } else { root.value.take().map(|v| v.0) }
}

/// The GLR parser between two tokens
struct TyGlr<'a> {
    g: TyGss<'a>,
    /// The nodes that the stacks end in
    frontier: Vec<usize>,
    /// The frontier after each symbol that was pushed: its first node and how many there are. Nothing
    /// changes these nodes, so the parser can go back to any of them.
    history: Vec<(usize, usize)>,
    /// For places in it, what `error_place` found from there, if it looked at them
    error_places: Vec<Option<Option<usize>>>,
    /// As in Env
    err_shifts: usize,
    nest: usize,
    /// Repairs, as in ty_go_on
    pending: std::collections::VecDeque<TyInsert<'a>>,
    buf: std::collections::VecDeque<Token<'a>>,
}

impl<'a> TyGlr<'a> {
    fn go(&mut self, next: Vec<usize>) {
        self.history.push((next[0], next.len()));
        self.frontier = next;
    }

    /// The last place where a stack takes the error symbol, and which is not within brackets that were
    /// closed since. What is found is kept for the places that were looked at, so each is looked at once.
    fn error_place(&mut self, t: &TyParseTables) -> Option<usize> {
        self.error_places.resize(self.history.len(), None);
        let mut seen = Vec::new();
        let mut from = self.history.len();
        let found = loop {
            let Some(p) = from.checked_sub(1) else { break None };
            if let Some(found) = self.error_places[p] {
                break found;
            }
            seen.push(p);
            if self.takes(t, p, 1, &mut (TY_TRIAL_STEPS as u64)) == Some(true) {
                break Some(p);
            }
            // Past the brackets that end here
            from = p;
            let mut closed = self.bracket(t, p).min(0);
            while closed < 0 && from > 0 {
                from -= 1;
                closed += self.bracket(t, from);
            }
        };
        for p in seen {
            self.error_places[p] = Some(found);
        }
        found
    }

    /// Where the parser goes on if the token ends what has the error, as `ty_leave`: the place, and whether
    /// `error` comes first there
    fn leave_place(&mut self, t: &TyParseTables, kind: usize) -> Option<(usize, bool)> {
        let closes = t.brackets[kind] == -1;
        if !(closes || t.recovers) {
            return None;
        }
        let mut steps = TY_TRIAL_STEPS as u64;
        let mut closed = 0;
        let mut left = false;
        for p in (0..self.history.len()).rev() {
            if closed == 0 {
                if closes && self.takes(t, p, kind, &mut steps)? {
                    return Some((p, false));
                }
                if (closes || left) && p + 1 < self.history.len() && self.takes_after_error(t, p, kind, &mut steps)? {
                    return Some((p, true));
                }
            }
            steps = steps.checked_sub(1)?;
            closed += self.bracket(t, p);
            if closed > 0 {
                let e = t.error(self.g.nodes[self.history[p].0].state);
                if !t.recovers || e.bracket == kind as i32 || t.in_category(e.inside, kind) {
                    return None;
                }
                closed = 0;
                left = true;
            }
        }
        None
    }

    /// Whether a stack takes the error symbol at the place, and then terminal `kind`
    fn takes_after_error(&mut self, t: &TyParseTables, place: usize, kind: usize, steps: &mut u64) -> Option<bool> {
        *steps = steps.checked_sub(1)?;
        let mark = self.g.edges.len();
        let (first, n) = self.history[place];
        let mut from: Vec<usize> = (first..first + n).collect();
        let mut w = TyGWork::new(*steps);
        let done = ty_glr_reduce(t, &mut self.g, &mut from, 1, &mut w);
        *steps = steps.saturating_sub(w.work);
        let mut takes = done.then_some(false);
        if done {
            let next = ty_glr_push(&mut self.g, &from, |s| ty_glr_actions(t, s, 1).filter_map(ty_glr_shift), None, NO_LOC.end);
            if !next.is_empty() {
                takes = ty_glr_takes(t, &mut self.g, &next, kind, steps);
            }
        }
        self.g.undo(mark);
        takes
    }

    fn takes(&mut self, t: &TyParseTables, place: usize, kind: usize, steps: &mut u64) -> Option<bool> {
        let (first, n) = self.history[place];
        let from: Vec<usize> = (first..first + n).collect();
        ty_glr_takes(t, &mut self.g, &from, kind, steps)
    }

    /// 1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0
    fn bracket(&self, t: &TyParseTables, place: usize) -> i32 {
        t.error(self.g.nodes[self.history[place].0].state).bracket.signum()
    }

    fn back(&mut self, place: usize) {
        self.history.truncate(place + 1);
        self.error_places.truncate(place + 1);
        let (first, n) = self.history[place];
        self.frontier = (first..first + n).collect();
    }

    /// Go back to the last place that takes the error symbol, and shift it instead of what was read since
    /// and, if it is discarded, the token. As `ty_try_recover`.
    fn recover(&mut self, t: &TyParseTables, tok: &Token<'a>, info: &SyntaxError, x: TyCx<'a>) -> bool {
        // Recovery just happened and this token still does not fit: discard it
        let again = tok.kind != 1 && self.err_shifts == TY_ERR_SHIFTS;
        if again && tok.kind == 0 {
            return false;
        }
        let Some(place) = self.error_place(t) else { return false };
        self.nest = match t.brackets[tok.kind] {
            1 if again => self.nest + 1,
            -1 if again => self.nest.saturating_sub(1),
            _ if again => self.nest,
            _ => 0,
        };
        self.shift_error(t, place, tok.loc, info, x);
        self.err_shifts = TY_ERR_SHIFTS;
        if !again && tok.kind != 1 {
            self.buf.push_front(tok.clone());
        }
        true
    }

    /// Go back to the place, and shift the error symbol instead of what was read since and what is at `last`
    fn shift_error(&mut self, t: &TyParseTables, place: usize, last: Loc, info: &SyntaxError, x: TyCx<'a>) {
        let start = self.history.get(place + 1).map_or(last.start, |&(dropped, _)| self.g.edges[self.g.nodes[dropped].edges[0]].leaf.as_ref().unwrap().loc.start);
        self.back(place);
        let error = Token { kind: 1, value: ty_err_val(x, info), loc: Loc { start, end: last.end }, text: "" };
        let mut w = TyGWork::new(u64::MAX);
        // #if trace
        x.tell(t, &self.g, &self.frontier, TyGlrEvent::Recover);
        // #end
        ty_glr_reduce(t, &mut self.g, &mut self.frontier, 1, &mut w);
        // #if trace
        x.tell(t, &self.g, &self.frontier, TyGlrEvent::Reduced(1, &w.made));
        // #end
        let next = ty_glr_push(&mut self.g, &self.frontier, |s| ty_glr_actions(t, s, 1).filter_map(ty_glr_shift), Some(&error), error.loc.end);
        self.go(next);
        // #if trace
        x.tell(t, &self.g, &self.frontier, TyGlrEvent::Pushed(Some(1)));
        // #end
    }
}

/// Parse with the GLR parser, and go on after errors as `ty_go_on`, up to `max` of them. `limit`: reductions
/// per token. (0: the default for both.)
fn ty_glr_run<'a>(t: &'static TyParseTables, state: usize, mut tokens: impl Iterator<Item = Token<'a>>, max: usize, limit: usize, max_depth: usize, x: TyCx<'a>) -> (Option<TyV<'a>>, Vec<SyntaxError>) {
    ty_glr_parse(t, state, tokens, max, limit, max_depth, x, None)
}

/// `seen`: see `ty_glr_eval`
fn ty_glr_parse<'a>(t: &'static TyParseTables, state: usize, mut tokens: impl Iterator<Item = Token<'a>>, max: usize, limit: usize, max_depth: usize, x: TyCx<'a>, seen: Option<TySeen<'_>>) -> (Option<TyV<'a>>, Vec<SyntaxError>) {
    let limit = if limit == 0 { TY_GLR_LIMIT } else { limit };
    let max = if max == 0 { TY_MAX_ERRORS } else { max };
    let mut next = move || tokens.next().expect("polypact: token sequence must end with EOF");
    let mut p = TyGlr { g: TyGss { nodes: vec![], edges: vec![] }, frontier: vec![], history: vec![], error_places: vec![], err_shifts: 0, nest: 0, pending: Default::default(), buf: Default::default() };
    let start = p.g.node(state, NO_LOC.end);
    p.go(vec![start]);
    // #if trace
    x.tell(t, &p.g, &p.frontier, TyGlrEvent::Start);
    // #end
    let mut errors: Vec<SyntaxError> = Vec::new();
    // Reductions so far, and how many the tokens so far may take
    let mut w = TyGWork::new(0);
    let mut count = TY_GLR_TOKENS;
    // There is no value at the end
    let mut lost = false;
    loop {
        let mut made = false;
        // #if trace
        let read = p.pending.is_empty();
        // #end
        let tok = match p.pending.pop_front() {
            Some(TyInsert { nt: Some(nt), tok }) => {
                let to = ty_glr_push(&mut p.g, &p.frontier, |s| t.goto_opt(s, nt).into_iter(), Some(&tok), tok.loc.end);
                p.go(to);
                // #if trace
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Insert(t.nt_names[nt]));
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Pushed(None));
                // #end
                continue;
            }
            Some(TyInsert { nt: None, tok }) => {
                // #if trace
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Insert(t.term_names[tok.kind]));
                // #end
                made = lost;
                tok
            }
            None => p.buf.pop_front().unwrap_or_else(&mut next),
        };
        // #if trace
        if read {
            x.tell(t, &p.g, &p.frontier, TyGlrEvent::Read(&tok));
        }
        // #end
        let kind = tok.kind;
        if kind == 1 {
            // An error token from the lexer has already been diagnosed
            let info = ty_token_error(&tok);
            // #if trace
            x.tell(t, &p.g, &p.frontier, TyGlrEvent::Error(Some(&info)));
            // #end
            errors.push(info.clone());
            if errors.len() >= max {
                return (None, errors);
            }
            if !(t.recovers && p.recover(t, &tok, &info, x)) {
                // #if trace
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Skip);
                // #end
                // Leave it out
                lost = true;
                p.err_shifts = TY_ERR_SHIFTS;
            }
            continue;
        }
        count += 1;
        w.max = count.saturating_mul(limit as u64);
        let (live, mark) = (p.frontier.len(), p.g.edges.len());
        if !ty_glr_reduce(t, &mut p.g, &mut p.frontier, kind, &mut w) {
            let message = ty_msg("too ambiguous: gave up after {0} reductions", &[&w.max.to_string()]);
            errors.push(ty_error(tok.loc, message, vec![], String::new()));
            return (None, errors);
        }
        if kind == 0 {
            if let Some(&n) = p.frontier.iter().find(|&&n| ty_glr_actions(t, p.g.nodes[n].state, 0).any(|c| c == -1)) {
                let root = p.g.nodes[n].edges[0];
                // #if trace
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Reduced(kind, &w.made));
                ty_glr_scores(t, &mut p.g, root);
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Done(root, !errors.is_empty()));
                // #end
                let value = ty_glr_eval(t, &mut p.g, root, &mut errors, max, ty_max_depth(max_depth), x, seen);
                return (value.filter(|_| !lost), errors);
            }
        }
        let shifted = p.g.edges.len();
        let to = ty_glr_push(&mut p.g, &p.frontier, |s| ty_glr_actions(t, s, kind).filter_map(ty_glr_shift), Some(&tok), tok.loc.end);
        if !to.is_empty() {
            for e in &mut p.g.edges[shifted..] {
                e.void = made;
            }
            // #if trace
            x.tell(t, &p.g, &p.frontier, TyGlrEvent::Reduced(kind, &w.made));
            // #end
            p.go(to);
            // #if trace
            x.tell(t, &p.g, &p.frontier, TyGlrEvent::Pushed(Some(kind)));
            // #end
            p.err_shifts = p.err_shifts.saturating_sub(1);
            continue;
        }
        // No stack takes the token. As in ty_go_on, right after an error this is not reported
        let info = (p.err_shifts == 0).then(|| ty_glr_syntax_error(t, &mut p.g, &p.frontier, live, &tok));
        p.g.undo(mark);
        p.frontier.truncate(live);
        // #if trace
        x.tell(t, &p.g, &p.frontier, TyGlrEvent::Error(info.as_ref()));
        // #end
        if errors.len() + usize::from(info.is_some()) >= max {
            errors.extend(info);
            return (None, errors);
        }
        let mut repair = |p: &mut TyGlr<'a>, keep| {
            let how = ty_apply_repair(t, keep, TyGlrTrial { t, g: &mut p.g }, &p.frontier, &tok, &mut p.pending, &mut p.buf, &mut next, x);
            p.g.undo(mark);
            // #if trace
            if let Some(how) = &how {
                x.tell(t, &p.g, &p.frontier, TyGlrEvent::Repair(how, keep));
            }
            // #end
            how
        };
        if t.repair {
            if let Some(how) = repair(&mut p, true) {
                errors.extend(info.map(|e| ty_repaired(&e, true, &how)));
                continue;
            }
        }
        errors.extend(info);
        let last = errors.last().unwrap().clone();
        if p.err_shifts == TY_ERR_SHIFTS && p.nest == 0 {
            if let Some((place, error)) = p.leave_place(t, kind) {
                if error {
                    // What was dropped ends where the last symbol ends
                    let end = p.g.nodes[p.frontier[0]].end;
                    p.shift_error(t, place, Loc { start: end, end }, &last, x);
                } else {
                    p.back(place);
                    // #if trace
                    x.tell(t, &p.g, &p.frontier, TyGlrEvent::Recover);
                    // #end
                }
                p.buf.push_front(tok);
                continue;
            }
        }
        if t.recovers && p.recover(t, &tok, &last, x) {
            continue;
        }
        lost = true;
        if repair(&mut p, false).is_none() {
            return (None, errors);
        }
    }
}

// #if dialects
/// `ty_try` with the GLR parser. It runs the actions, and every alternative of another dialect is noted.
fn ty_glr_try<'a>(d: &TyDialects, chosen: usize, other: usize, state: usize, text: &'a str, limit: usize, max_depth: usize, x: TyCx<'a>) -> Option<Vec<TyNote>> {
    let mut notes: Vec<TyNote> = Vec::new();
    let mut seen = |token: bool, i: usize, loc: Loc| {
        if notes.len() < TY_MAX_ERRORS {
            d.note(chosen, &mut notes, loc, if token { d.terms[i] } else { d.prods[i].0 } as usize);
        }
    };
    if !ty_glr_parse(d.table(other), state, ty_lexer_new(d.lexer(other), text, x), 1, limit, max_depth, x, Some(&mut seen)).1.is_empty() {
        return None;
    }
    d.note_skips(chosen, other, text, &mut notes);
    Some(notes)
}
// #end

// ---------------- S-expressions (canonical form for cross-language tests) ----------------

/// Canonical S-expression (identical across target languages). Automatic location fields are omitted.
pub trait ToSexp {
    /// Add it to `out`
    fn sexp(&self, out: &mut String);
    /// Form used at the top level: an option is shown as its value.
    fn sexp_top(&self, out: &mut String) {
        self.sexp(out)
    }
}

/// Convert a value to its canonical S-expression.
pub fn to_sexp<T: ToSexp + ?Sized>(v: &T) -> String {
    let mut out = String::new();
    v.sexp_top(&mut out);
    out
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
    let mut s = format!("{:e}", f);
    // Of two shortest numbers that are equally near, `{:e}` gives the upper one; others the even one
    let places = s.trim_start_matches('-').find('e').unwrap().saturating_sub(2);
    let even = format!("{:.*e}", places, f);
    if even.parse() == Ok(f) {
        s = even;
    }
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

impl ToSexp for i64 {
    fn sexp(&self, out: &mut String) {
        out.push_str(&self.to_string());
    }
}

impl ToSexp for f64 {
    fn sexp(&self, out: &mut String) {
        out.push_str(&ty_sexp_float(*self));
    }
}

impl ToSexp for bool {
    fn sexp(&self, out: &mut String) {
        out.push_str(if *self { "true" } else { "false" });
    }
}

impl ToSexp for String {
    fn sexp(&self, out: &mut String) {
        out.push_str(&ty_sexp_str(self));
    }
}

impl ToSexp for () {
    fn sexp(&self, out: &mut String) {
        out.push_str("()");
    }
}

impl ToSexp for Loc {
    fn sexp(&self, out: &mut String) {
        out.push_str(&format!("@{}:{}-{}:{}", self.start.line, self.start.col, self.end.line, self.end.col));
    }
}

impl ToSexp for &str {
    fn sexp(&self, out: &mut String) {
        out.push_str(&ty_sexp_str(self));
    }
}

impl<T: ToSexp> ToSexp for &[T] {
    fn sexp(&self, out: &mut String) {
        out.push('[');
        for (i, x) in self.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            x.sexp(out);
        }
        out.push(']');
    }
}

impl<T: ToSexp> ToSexp for Vec<T> {
    fn sexp(&self, out: &mut String) {
        self.as_slice().sexp(out);
    }
}

impl<T: ToSexp> ToSexp for Option<T> {
    fn sexp(&self, out: &mut String) {
        match self {
            None => out.push_str("None"),
            Some(x) => {
                out.push_str("(Some ");
                x.sexp(out);
                out.push(')');
            }
        }
    }
    fn sexp_top(&self, out: &mut String) {
        match self {
            None => out.push_str("None"),
            Some(x) => x.sexp(out),
        }
    }
}

macro_rules! ty_sexp_tuple {
    ($a:ident 0 $(, $t:ident $i:tt)+) => {
        impl<$a: ToSexp, $($t: ToSexp),+> ToSexp for ($a, $($t,)+) {
            fn sexp(&self, out: &mut String) {
                out.push_str("#(");
                self.0.sexp(out);
                $(
                    out.push(' ');
                    self.$i.sexp(out);
                )+
                out.push(')');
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
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
ty_sexp_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);

fn ty_sexp_error(out: &mut String, loc: Loc, message: &str, expected: &dyn ToSexp, found: &str) {
    out.push_str("{SyntaxError :loc ");
    loc.sexp(out);
    out.push_str(" :message ");
    message.sexp(out);
    out.push_str(" :expected ");
    expected.sexp(out);
    out.push_str(" :found ");
    found.sexp(out);
    out.push('}');
}

impl ToSexp for SyntaxError {
    fn sexp(&self, out: &mut String) {
        ty_sexp_error(out, self.loc, &self.message, &self.expected, &self.found);
    }
}

// ---------------------------------------------------------------------------
// end of polypact runtime
// ---------------------------------------------------------------------------
