//! Regular expressions for token patterns: over characters, matched on the bytes of their UTF-8.
//!
//! Supported syntax:
//!   literal characters, `.`, `[...]`, `[^...]`, `( )`, `|`, `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`,
//!   escapes `\n \t \r \0 \xHH \u{H...} \d \D \w \W \s \S \p{..} \P{..}`, and escaped punctuation.
//! `.`, a class and `\D \W \S` match one whole character. In input that is not valid UTF-8, a byte
//! that belongs to no character counts as U+FFFD, so whatever matches U+FFFD matches it (see
//! `lexgen`, which also makes sure that no token starts or ends inside a character).
//! `\xHH` above `\x7F` names a byte, and a class with such a byte in it is a set of bytes.
//! Anchors (`^`, `$`) and backreferences are not supported (not needed for lexing).

use std::fmt;

/// A 256-bit byte set.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ByteSet(pub [u64; 4]);

impl ByteSet {
    pub fn empty() -> Self {
        ByteSet([0; 4])
    }
    pub fn full() -> Self {
        ByteSet([!0; 4])
    }
    pub fn single(b: u8) -> Self {
        let mut s = Self::empty();
        s.insert(b);
        s
    }
    pub fn range(lo: u8, hi: u8) -> Self {
        let mut s = Self::empty();
        for b in lo..=hi {
            s.insert(b);
        }
        s
    }
    pub fn insert(&mut self, b: u8) {
        self.0[(b >> 6) as usize] |= 1 << (b & 63);
    }
    pub fn contains(&self, b: u8) -> bool {
        self.0[(b >> 6) as usize] & (1 << (b & 63)) != 0
    }
    pub fn union(&self, o: &ByteSet) -> ByteSet {
        let mut r = *self;
        for i in 0..4 {
            r.0[i] |= o.0[i];
        }
        r
    }
    pub fn complement(&self) -> ByteSet {
        let mut r = *self;
        for i in 0..4 {
            r.0[i] = !r.0[i];
        }
        r
    }
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }
}

impl fmt::Debug for ByteSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[")?;
        let mut b = 0u16;
        while b < 256 {
            if self.contains(b as u8) {
                let lo = b;
                while b + 1 < 256 && self.contains((b + 1) as u8) {
                    b += 1;
                }
                if lo == b {
                    write!(f, "{:?}", lo as u8 as char)?;
                } else {
                    write!(f, "{:?}-{:?}", lo as u8 as char, b as u8 as char)?;
                }
            }
            b += 1;
        }
        write!(f, "]")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Re {
    /// Empty string
    Epsilon,
    /// One byte: an ASCII character, or a byte named by `\xHH`
    Set(ByteSet),
    /// One character, of which some member is not ASCII
    Chars(CharSet),
    Concat(Vec<Re>),
    Alt(Vec<Re>),
    Star(Box<Re>),
    Plus(Box<Re>),
    Opt(Box<Re>),
    Repeat(Box<Re>, u32, Option<u32>),
}

impl Re {
    pub fn literal(s: &str) -> Re {
        let v: Vec<Re> = s.bytes().map(|b| Re::Set(ByteSet::single(b))).collect();
        if v.len() == 1 {
            v.into_iter().next().unwrap()
        } else {
            Re::Concat(v)
        }
    }

    /// One of these characters
    fn chars(set: CharSet) -> Re {
        match set.to_ascii() {
            Some(b) => Re::Set(b),
            None => Re::Chars(set),
        }
    }

    /// Whether it can match the empty string.
    pub fn nullable(&self) -> bool {
        match self {
            Re::Epsilon => true,
            Re::Set(_) | Re::Chars(_) => false,
            Re::Concat(v) => v.iter().all(|r| r.nullable()),
            Re::Alt(v) => v.iter().any(|r| r.nullable()),
            Re::Star(_) | Re::Opt(_) => true,
            Re::Plus(r) => r.nullable(),
            Re::Repeat(r, min, _) => *min == 0 || r.nullable(),
        }
    }

    /// Whether it names a byte above `\x7F`, which is only a part of a character.
    pub fn has_raw_bytes(&self) -> bool {
        match self {
            Re::Epsilon | Re::Chars(_) => false,
            Re::Set(s) => s.0[2] | s.0[3] != 0,
            Re::Concat(v) | Re::Alt(v) => v.iter().any(|r| r.has_raw_bytes()),
            Re::Star(r) | Re::Plus(r) | Re::Opt(r) | Re::Repeat(r, _, _) => r.has_raw_bytes(),
        }
    }

    /// About how many NFA states it takes, with the repetitions written out.
    pub fn size(&self) -> u64 {
        match self {
            Re::Epsilon => 1,
            Re::Set(_) => 2,
            Re::Chars(c) => c.utf8_size(),
            Re::Concat(v) => v.iter().fold(0, |n, r| n.saturating_add(r.size())),
            Re::Alt(v) => v.iter().fold(2, |n, r| n.saturating_add(r.size())),
            Re::Star(r) | Re::Plus(r) | Re::Opt(r) => r.size().saturating_add(1),
            Re::Repeat(r, min, max) => {
                let n = max.unwrap_or(min.saturating_add(1)) as u64;
                (r.size().saturating_add(1)).saturating_mul(n).max(1)
            }
        }
    }
}

/// Syntax error: byte range `[lo, hi)` within the regex body, and a message.
#[derive(Debug, Clone, PartialEq)]
pub struct ReError {
    pub lo: usize,
    pub hi: usize,
    pub msg: String,
}

pub const MAX_REPEAT: u32 = 1000;

/// Parentheses and repetitions nested deeper than this are an error: the passes over a regex
/// recurse. (Hand-written patterns nest a few levels.)
pub const MAX_NESTING: usize = 200;

pub fn parse(src: &str) -> Result<Re, ReError> {
    let mut p = ReParser { s: src.as_bytes(), src, i: 0, depth: 0, height: 0 };
    let r = p.alt()?;
    if p.i < p.s.len() {
        // `alt` only stops at `)`.
        return Err(p.error(p.i, p.i + 1, "unmatched `)`"));
    }
    Ok(r)
}

struct ReParser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    /// Parentheses open at the cursor
    depth: usize,
    /// The height of what was read last
    height: usize,
}

impl<'a> ReParser<'a> {
    fn error(&self, lo: usize, hi: usize, msg: impl Into<String>) -> ReError {
        // Whole characters
        let inside = |i: &usize| self.s.get(*i).is_some_and(|b| b & 0xC0 == 0x80);
        let lo = (0..=lo).rev().find(|i| !inside(i)).unwrap_or(0);
        let hi = (hi..self.s.len()).find(|i| !inside(i)).unwrap_or(self.s.len()).max(lo);
        ReError { lo, hi, msg: msg.into() }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn alt(&mut self) -> Result<Re, ReError> {
        let mut alts = vec![self.concat()?];
        while self.peek() == Some(b'|') {
            self.i += 1;
            let height = self.height;
            alts.push(self.concat()?);
            self.height = height.max(self.height);
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap() } else { Re::Alt(alts) })
    }

    fn concat(&mut self) -> Result<Re, ReError> {
        let mut items = Vec::new();
        let mut height = 0;
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            self.height = 0;
            items.push(self.repeat()?);
            height = height.max(self.height);
        }
        self.height = height;
        Ok(match items.len() {
            0 => Re::Epsilon,
            1 => items.pop().unwrap(),
            _ => Re::Concat(items),
        })
    }

    /// One more level around what was just read, whose operator starts at `lo`
    fn nest(&mut self, lo: usize) -> Result<(), ReError> {
        self.height += 1;
        if self.depth + self.height > MAX_NESTING {
            return Err(self.error(lo, lo + 1, format!("nested too deeply (at most {} levels)", MAX_NESTING)));
        }
        Ok(())
    }

    fn repeat(&mut self) -> Result<Re, ReError> {
        let mut r = self.atom()?;
        let mut repeated = false;
        loop {
            if let Some(b'*' | b'+' | b'?' | b'{') = self.peek() {
                // (Elsewhere `*?` is a lazy repetition, and `*+` one that gives nothing back)
                if repeated {
                    return Err(self.error(self.i, self.i + 1, "a repetition of a repetition needs parentheses, as in `(a*)?`; there are no lazy ones"));
                }
                repeated = true;
                self.nest(self.i)?;
            }
            match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    r = Re::Star(Box::new(r));
                }
                Some(b'+') => {
                    self.i += 1;
                    r = Re::Plus(Box::new(r));
                }
                Some(b'?') => {
                    self.i += 1;
                    r = Re::Opt(Box::new(r));
                }
                Some(b'{') => {
                    let lo = self.i;
                    self.i += 1;
                    let min = self.number().ok_or_else(|| self.error(lo, self.i + 1, "expected a number in `{n,m}`"))?;
                    let max = if self.peek() == Some(b',') {
                        self.i += 1;
                        if self.peek() == Some(b'}') {
                            None
                        } else {
                            Some(self.number().ok_or_else(|| self.error(lo, self.i + 1, "expected a number in `{n,m}`"))?)
                        }
                    } else {
                        Some(min)
                    };
                    if self.peek() != Some(b'}') {
                        return Err(self.error(lo, self.i + 1, "expected `}` to close the repetition"));
                    }
                    self.i += 1;
                    if let Some(m) = max {
                        if m < min {
                            return Err(self.error(lo, self.i, format!("invalid repetition: {} > {}", min, m)));
                        }
                    }
                    if min > MAX_REPEAT || max.is_some_and(|m| m > MAX_REPEAT) {
                        return Err(self.error(lo, self.i, format!("repetition count must be at most {}", MAX_REPEAT)));
                    }
                    r = Re::Repeat(Box::new(r), min, max);
                }
                _ => break,
            }
        }
        Ok(r)
    }

    fn number(&mut self) -> Option<u32> {
        let lo = self.i;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.i += 1;
        }
        if lo == self.i {
            return None;
        }
        std::str::from_utf8(&self.s[lo..self.i]).ok()?.parse().ok()
    }

    fn atom(&mut self) -> Result<Re, ReError> {
        let lo = self.i;
        let c = self.peek().unwrap();
        match c {
            b'(' => {
                self.i += 1;
                self.nest(lo)?;
                self.depth += 1;
                let r = self.alt()?;
                self.depth -= 1;
                self.nest(lo)?;
                if self.peek() != Some(b')') {
                    return Err(self.error(lo, lo + 1, "unclosed `(`"));
                }
                self.i += 1;
                Ok(r)
            }
            b'[' => self.class(),
            b'.' => {
                self.i += 1;
                Ok(Re::Chars(CharSet::range('\n' as u32, '\n' as u32).complement()))
            }
            b'*' | b'+' | b'?' | b'{' => Err(self.error(lo, lo + 1, format!("`{}` has nothing to repeat", c as char))),
            b'^' | b'$' => Err(self.error(lo, lo + 1, format!("anchors are not supported; escape it as `\\{}`", c as char))),
            b'\\' => {
                let a = self.escape(false)?;
                Ok(match (a.bytes, a.chars) {
                    (_, Some(cs)) => Re::chars(cs),
                    (Some(b), None) => Re::Set(b),
                    (None, None) => unreachable!(),
                })
            }
            _ => {
                // Treat one UTF-8 character as a byte sequence.
                let ch = self.src[self.i..].chars().next().unwrap();
                self.i += ch.len_utf8();
                let mut buf = [0u8; 4];
                Ok(Re::literal(ch.encode_utf8(&mut buf)))
            }
        }
    }

    /// Read an escape starting with `\`.
    fn escape(&mut self, in_class: bool) -> Result<Atom, ReError> {
        let lo = self.i;
        self.i += 1;
        let Some(c) = self.peek() else {
            return Err(self.error(lo, lo + 1, "trailing `\\`"));
        };
        self.i += 1;
        let ascii = |pairs: &[(u8, u8)]| {
            let mut b = ByteSet::empty();
            for &(x, y) in pairs {
                b = b.union(&ByteSet::range(x, y));
            }
            b
        };
        let digit = ascii(&[(b'0', b'9')]);
        let word = ascii(&[(b'0', b'9'), (b'a', b'z'), (b'A', b'Z'), (b'_', b'_')]);
        let space = ascii(&[(b' ', b' '), (b'\t', b'\r')]);
        // The class letters are ASCII-only; their complements are over all characters, or over the
        // bytes in a class of bytes
        let neg = |b: ByteSet| Atom { bytes: Some(b.complement()), chars: Some(CharSet::from_bytes(&b).complement()), single: None };
        Ok(match c {
            b'n' => Atom::ascii(b'\n'),
            b't' => Atom::ascii(b'\t'),
            b'r' => Atom::ascii(b'\r'),
            b'0' => Atom::ascii(0),
            b'd' => Atom::ascii_set(digit),
            b'D' => neg(digit),
            b'w' => Atom::ascii_set(word),
            b'W' => neg(word),
            b's' => Atom::ascii_set(space),
            b'S' => neg(space),
            b'x' => {
                let h = self.s.get(self.i..self.i + 2).filter(|h| h.iter().all(u8::is_ascii_hexdigit)).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) if v < 0x80 => {
                        self.i += 2;
                        Atom::ascii(v)
                    }
                    Some(v) => {
                        // A byte, which is no character of its own
                        self.i += 2;
                        Atom { bytes: Some(ByteSet::single(v)), chars: None, single: Some(v as u32) }
                    }
                    None => return Err(self.error(lo, self.i + 2, "expected two hex digits after `\\x`")),
                }
            }
            b'u' => {
                if self.peek() != Some(b'{') {
                    return Err(self.error(lo, self.i, "expected `{` after `\\u`, as in `\\u{3B1}`"));
                }
                let start = self.i + 1;
                let Some(close) = self.s[start..].iter().position(|&b| b == b'}').map(|k| start + k) else {
                    return Err(self.error(lo, self.i + 1, "expected `}` to close `\\u{`"));
                };
                self.i = close + 1;
                let v = std::str::from_utf8(&self.s[start..close]).ok().filter(|h| !h.is_empty() && h.len() <= 6 && h.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|h| u32::from_str_radix(h, 16).ok());
                match v.and_then(char::from_u32) {
                    Some(ch) => Atom::char(ch),
                    None => return Err(self.error(lo, self.i, "`\\u{...}` needs a Unicode scalar value in hex (at most 10FFFF, not a surrogate)")),
                }
            }
            b'p' | b'P' => {
                let name = if self.peek() == Some(b'{') {
                    let start = self.i + 1;
                    let Some(close) = self.s[start..].iter().position(|&b| b == b'}').map(|k| start + k) else {
                        return Err(self.error(lo, self.i + 1, format!("expected `}}` to close `\\{}{{`", c as char)));
                    };
                    self.i = close + 1;
                    &self.src[start..close]
                } else if self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
                    self.i += 1;
                    &self.src[self.i - 1..self.i]
                } else {
                    return Err(self.error(lo, self.i, format!("expected a property after `\\{}`, as in `\\{}{{L}}`", c as char, c as char)));
                };
                let Some(set) = CharSet::property(name) else {
                    let msg = format!("unknown Unicode property `{}`{}", name, CharSet::property_hint(name));
                    return Err(self.error(lo, self.i, msg));
                };
                let set = if c == b'P' { set.complement() } else { set };
                Atom { bytes: None, chars: Some(set), single: None }
            }
            c if c.is_ascii_punctuation() => Atom::ascii(c),
            _ => {
                let what = if in_class { "in character class" } else { "" };
                return Err(self.error(lo, self.i, format!("unknown escape `\\{}` {}", c as char, what).trim_end().to_string()));
            }
        })
    }

    fn class(&mut self) -> Result<Re, ReError> {
        let lo = self.i;
        self.i += 1; // [
        let negate = if self.peek() == Some(b'^') {
            self.i += 1;
            true
        } else {
            false
        };
        // Items with their spans; whether the class has Unicode in it is known only at the end
        let mut items: Vec<(Atom, usize, usize)> = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.peek() else {
                return Err(self.error(lo, lo + 1, "unclosed character class `[`"));
            };
            if c == b']' && !first {
                self.i += 1;
                break;
            }
            first = false;
            let item_lo = self.i;
            let a = self.class_atom()?;
            // Range a-z
            if let Some(x) = a.single {
                if self.peek() == Some(b'-') && self.s.get(self.i + 1).is_some_and(|&n| n != b']') {
                    self.i += 1;
                    let b = self.class_atom()?;
                    let Some(y) = b.single else {
                        return Err(self.error(item_lo, self.i, "a range end must be a single character"));
                    };
                    // `\x80-\xFF` is a range of bytes; the other end may be ASCII, which is both
                    let raw = a.chars.is_none() || b.chars.is_none();
                    if raw && (a.bytes.is_none() || b.bytes.is_none()) {
                        return Err(self.error(item_lo, self.i, "a range cannot go from a byte (`\\xHH` above `\\x7F`) to a Unicode character; write both as characters, or `\\u{...}`"));
                    }
                    if y < x {
                        return Err(self.error(item_lo, self.i, "invalid range: start is greater than end"));
                    }
                    let chars = if raw { None } else { Some(CharSet::range(x, y)) };
                    let bytes = if raw || y < 0x80 { Some(ByteSet::range(x as u8, y as u8)) } else { None };
                    items.push((Atom { bytes, chars, single: None }, item_lo, self.i));
                    continue;
                }
            }
            items.push((a, item_lo, self.i));
        }
        // A class that names a byte is a set of bytes
        if items.iter().any(|(a, _, _)| a.chars.is_none()) && items.iter().all(|(a, _, _)| a.bytes.is_some()) {
            let mut set = ByteSet::empty();
            for (a, _, _) in &items {
                set = set.union(a.bytes.as_ref().unwrap());
            }
            if negate {
                set = set.complement();
            }
            if set.is_empty() {
                return Err(self.error(lo, self.i, "character class matches nothing"));
            }
            return Ok(Re::Set(set));
        }
        // A class of characters
        let mut set = CharSet::default();
        for (a, ilo, ihi) in &items {
            match &a.chars {
                Some(c) => set = set.union(c),
                None => return Err(self.error(*ilo, *ihi, "a byte above `\\x7F` cannot be in a class of Unicode characters; write the character, or `\\u{...}`")),
            }
        }
        if negate {
            set = set.complement();
        }
        if set.is_empty() {
            return Err(self.error(lo, self.i, "character class matches nothing"));
        }
        Ok(Re::chars(set))
    }

    /// One item in a character class.
    fn class_atom(&mut self) -> Result<Atom, ReError> {
        let c = self.peek().unwrap();
        if c == b'\\' {
            return self.escape(true);
        }
        let ch = self.src[self.i..].chars().next().unwrap();
        self.i += ch.len_utf8();
        Ok(Atom::char(ch))
    }
}

/// One item of a character class, both as bytes (if it has a byte meaning) and as code points
/// (if it has a character meaning).
struct Atom {
    bytes: Option<ByteSet>,
    chars: Option<CharSet>,
    /// The code point, or the byte, if it is a single one (a range endpoint)
    single: Option<u32>,
}

impl Atom {
    fn ascii(b: u8) -> Atom {
        Atom { bytes: Some(ByteSet::single(b)), chars: Some(CharSet::range(b as u32, b as u32)), single: Some(b as u32) }
    }

    fn ascii_set(b: ByteSet) -> Atom {
        Atom { bytes: Some(b), chars: Some(CharSet::from_bytes(&b)), single: None }
    }

    fn char(ch: char) -> Atom {
        if (ch as u32) < 0x80 {
            return Atom::ascii(ch as u8);
        }
        Atom { bytes: None, chars: Some(CharSet::range(ch as u32, ch as u32)), single: Some(ch as u32) }
    }
}

/// A set of Unicode scalar values: sorted, disjoint, non-adjacent inclusive ranges.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CharSet(Vec<(u32, u32)>);

const MAX_CHAR: u32 = 0x10FFFF;

/// Long names of the general categories
const LONG_NAMES: &[(&str, &str)] = &[
    ("Letter", "L"),
    ("Uppercase_Letter", "Lu"),
    ("Lowercase_Letter", "Ll"),
    ("Titlecase_Letter", "Lt"),
    ("Modifier_Letter", "Lm"),
    ("Other_Letter", "Lo"),
    ("Mark", "M"),
    ("Nonspacing_Mark", "Mn"),
    ("Spacing_Mark", "Mc"),
    ("Enclosing_Mark", "Me"),
    ("Number", "N"),
    ("Decimal_Number", "Nd"),
    ("Letter_Number", "Nl"),
    ("Other_Number", "No"),
    ("Punctuation", "P"),
    ("Connector_Punctuation", "Pc"),
    ("Dash_Punctuation", "Pd"),
    ("Open_Punctuation", "Ps"),
    ("Close_Punctuation", "Pe"),
    ("Initial_Punctuation", "Pi"),
    ("Final_Punctuation", "Pf"),
    ("Other_Punctuation", "Po"),
    ("Symbol", "S"),
    ("Math_Symbol", "Sm"),
    ("Currency_Symbol", "Sc"),
    ("Modifier_Symbol", "Sk"),
    ("Other_Symbol", "So"),
    ("Separator", "Z"),
    ("Space_Separator", "Zs"),
    ("Line_Separator", "Zl"),
    ("Paragraph_Separator", "Zp"),
    ("Other", "C"),
    ("Control", "Cc"),
    ("Format", "Cf"),
    ("Private_Use", "Co"),
];

impl CharSet {
    pub fn range(lo: u32, hi: u32) -> CharSet {
        CharSet(vec![(lo, hi)]).without_surrogates()
    }

    /// The set as bytes, if it has only ASCII characters
    fn to_ascii(&self) -> Option<ByteSet> {
        if self.0.last().is_some_and(|&(_, hi)| hi >= 0x80) {
            return None;
        }
        Some(self.0.iter().fold(ByteSet::empty(), |b, &(lo, hi)| b.union(&ByteSet::range(lo as u8, hi as u8))))
    }

    /// The ASCII members of a byte set
    fn from_bytes(b: &ByteSet) -> CharSet {
        let mut v: Vec<(u32, u32)> = Vec::new();
        for c in 0..0x80u32 {
            if b.contains(c as u8) {
                match v.last_mut() {
                    Some(last) if last.1 + 1 == c => last.1 = c,
                    _ => v.push((c, c)),
                }
            }
        }
        CharSet(v)
    }

    /// A property by its short or long name: a general category (`L`, `Letter`, `Lu`,
    /// `Uppercase_Letter`, ..., also `gc=L`), `XID_Start`, `XID_Continue`, `White_Space`, `Any`,
    /// a script (`Script=Hiragana`, `sc=Hira`) or the script extensions (`Script_Extensions=Hira`,
    /// `scx=Hira`: also the characters several scripts share, such as `ー`)
    pub fn property(name: &str) -> Option<CharSet> {
        if let Some((key, value)) = name.split_once('=') {
            let extensions = match key {
                "General_Category" | "gc" => return CharSet::property(value).filter(|_| value.len() <= 2 || LONG_NAMES.iter().any(|(long, _)| *long == value)),
                "Script" | "sc" => false,
                "Script_Extensions" | "scx" => true,
                _ => return None,
            };
            let (_, _, sc, scx) = super::unicode::SCRIPTS.iter().find(|(long, short, _, _)| *long == value || *short == value)?;
            return Some(CharSet(if extensions && !scx.is_empty() { scx } else { sc }.to_vec()));
        }
        if name == "Any" {
            return Some(CharSet::range(0, MAX_CHAR));
        }
        let name = LONG_NAMES.iter().find(|(long, _)| *long == name).map_or(name, |(_, short)| short);
        super::unicode::PROPERTIES.iter().find(|(k, _)| *k == name).map(|(_, r)| CharSet(r.to_vec()))
    }

    /// What `name`, which is no property, may have been meant to be
    fn property_hint(name: &str) -> String {
        const KEYS: [&str; 6] = ["Script", "sc", "Script_Extensions", "scx", "General_Category", "gc"];
        let plain = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        let script = |v: &str| super::unicode::SCRIPTS.iter().flat_map(|(long, short, _, _)| [*long, *short]).find(|k| plain(k) == plain(v));
        let value = |v: &str| super::unicode::PROPERTIES.iter().map(|(k, _)| *k).chain(LONG_NAMES.iter().map(|(k, _)| *k)).chain(["Any"]).find(|k| plain(k) == plain(v));
        let found = match name.split_once('=') {
            Some((k, v)) => {
                let Some(key) = KEYS.iter().find(|x| plain(x) == plain(k)) else {
                    return "; properties with a value are `Script=...`, `Script_Extensions=...` and `General_Category=...`".into();
                };
                if key.starts_with(['G', 'g']) { value(v) } else { script(v) }.map(|v| format!("{}={}", key, v))
            }
            None => value(name).map(|v| v.to_string()).or_else(|| script(name).map(|v| format!("Script={}", v))),
        };
        found.map_or(String::new(), |f| format!("; did you mean `{}`?", f))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.0
    }

    pub fn contains(&self, c: u32) -> bool {
        self.0.iter().any(|&(lo, hi)| lo <= c && c <= hi)
    }

    pub fn union(&self, o: &CharSet) -> CharSet {
        let mut v: Vec<(u32, u32)> = self.0.iter().chain(o.0.iter()).copied().collect();
        v.sort();
        let mut out: Vec<(u32, u32)> = Vec::new();
        for (lo, hi) in v {
            match out.last_mut() {
                Some(last) if lo <= last.1.saturating_add(1) => last.1 = last.1.max(hi),
                _ => out.push((lo, hi)),
            }
        }
        CharSet(out)
    }

    pub fn complement(&self) -> CharSet {
        let mut out = Vec::new();
        let mut next = 0u32;
        for &(lo, hi) in &self.0 {
            if lo > next {
                out.push((next, lo - 1));
            }
            next = hi + 1;
        }
        if next <= MAX_CHAR {
            out.push((next, MAX_CHAR));
        }
        CharSet(out).without_surrogates()
    }

    fn without_surrogates(self) -> CharSet {
        let mut out = Vec::new();
        for (lo, hi) in self.0 {
            if hi < 0xD800 || lo > 0xDFFF {
                out.push((lo, hi));
                continue;
            }
            if lo < 0xD800 {
                out.push((lo, 0xD7FF));
            }
            if hi > 0xDFFF {
                out.push((0xE000, hi));
            }
        }
        CharSet(out)
    }

    /// The UTF-8 encodings of the members: byte-range sequences, in the order of the characters
    pub fn utf8(&self) -> Vec<Vec<(u8, u8)>> {
        let mut seqs = Vec::new();
        for &(lo, hi) in &self.0 {
            utf8_sequences(lo, hi, &mut seqs);
        }
        seqs
    }

    /// About how many NFA states the encodings take
    fn utf8_size(&self) -> u64 {
        2 + self.utf8().iter().map(|s| s.len() as u64).sum::<u64>()
    }
}

/// Splits `[lo, hi]` into ranges whose UTF-8 encodings are byte-range sequences: in each,
/// every byte position ranges independently.
fn utf8_sequences(lo: u32, hi: u32, out: &mut Vec<Vec<(u8, u8)>>) {
    // Ranges of one encoded length
    for (a, b) in [(0, 0x7F), (0x80, 0x7FF), (0x800, 0xFFFF), (0x10000, MAX_CHAR)] {
        if lo <= b && hi >= a && (lo < a || hi > b) {
            utf8_sequences(lo.max(a), hi.min(b), out);
            // The rest, on the other side(s) of this length's range
            if lo < a {
                utf8_sequences(lo, a - 1, out);
            }
            if hi > b {
                utf8_sequences(b + 1, hi, out);
            }
            return;
        }
    }
    let n = char::from_u32(lo).map_or(3, |c| c.len_utf8());
    for i in 1..n {
        let m: u32 = (1 << (6 * i)) - 1;
        if lo & !m != hi & !m {
            if lo & m != 0 {
                utf8_sequences(lo, lo | m, out);
                utf8_sequences((lo | m) + 1, hi, out);
                return;
            }
            if hi & m != m {
                utf8_sequences(lo, (hi & !m) - 1, out);
                utf8_sequences(hi & !m, hi, out);
                return;
            }
        }
    }
    let enc = |c: u32| -> Vec<u8> {
        let mut buf = [0u8; 4];
        char::from_u32(c).unwrap().encode_utf8(&mut buf).as_bytes().to_vec()
    };
    let (a, b) = (enc(lo), enc(hi));
    out.push(a.into_iter().zip(b).collect());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert!(parse("[0-9]+").is_ok());
        assert!(parse("[a-zA-Z_][a-zA-Z0-9_]*").is_ok());
        assert!(parse(r#""([^"\\]|\\.)*""#).is_ok());
        assert!(parse(r"#[^\n]*").is_ok());
        assert!(parse("a{2,3}").is_ok());
        assert!(parse(r"\/\/").is_ok());
    }

    #[test]
    fn errors() {
        assert_eq!(parse("(ab").unwrap_err().msg, "unclosed `(`");
        assert_eq!(parse("ab)").unwrap_err().msg, "unmatched `)`");
        assert_eq!(parse("*a").unwrap_err().msg, "`*` has nothing to repeat");
        assert_eq!(parse("[z-a]").unwrap_err().msg, "invalid range: start is greater than end");
        assert_eq!(parse("a{3,1}").unwrap_err().msg, "invalid repetition: 3 > 1");
        assert!(parse("^a").is_err());
        let e = parse("a\\x1é").unwrap_err();
        assert_eq!((e.lo, e.hi, e.msg.as_str()), (1, 6, "expected two hex digits after `\\x`"));
        assert!(parse("\\x+1").is_err() && parse("\\u{+41}").is_err());
        assert!(parse(r"\p{Letter}").is_ok());
        assert_eq!(parse(r"\p{Letters}").unwrap_err().msg, "unknown Unicode property `Letters`");
        assert_eq!(parse(r"\p{lu}").unwrap_err().msg, "unknown Unicode property `lu`; did you mean `Lu`?");
        assert!(parse(r"\p{gc=Lu}").is_ok());
        for (bad, hint) in [
            ("sc=hiragana", "; did you mean `sc=Hiragana`?"),
            ("Hiragana", "; did you mean `Script=Hiragana`?"),
            ("script=Hira", "; did you mean `Script=Hira`?"),
            ("gc=XID_Start", "; did you mean `gc=XID_Start`?"),
            ("sc=Klingon", ""),
        ] {
            assert_eq!(parse(&format!("\\p{{{}}}", bad)).unwrap_err().msg, format!("unknown Unicode property `{}`{}", bad, hint));
        }
        assert!(parse(r"[\xFFα]").unwrap_err().msg.starts_with("a byte above"));
        assert!(parse(r"\u{D800}").is_err());
        assert!(parse(r"\u{110000}").is_err());
    }

    #[test]
    fn scripts() {
        let has = |p: &str, c: char| CharSet::property(p).unwrap().contains(c as u32);
        assert!(has("sc=Hira", 'あ') && !has("sc=Hira", 'ア') && has("Script=Katakana", 'ア') && has("sc=Hani", '漢'));
        assert!(has("sc=Common", 'ー') && !has("sc=Hira", 'ー') && has("scx=Hira", 'ー') && has("scx=Kana", 'ー'));
        assert!(has("Script_Extensions=Greek", 'α') && has("sc=Latn", 'z') && !has("sc=Latn", '1'));
        assert_eq!(CharSet::property("Script=Hiragana"), CharSet::property("sc=Hira"));
        // The scripts are disjoint, and no table has an unsorted or empty range
        let mut all = CharSet::default();
        let count = |s: &CharSet| s.ranges().iter().map(|(lo, hi)| hi - lo + 1).sum::<u32>();
        let mut n = 0;
        for (long, short, sc, scx) in super::super::unicode::SCRIPTS {
            assert!(short.len() == 4 && long.len() >= 2);
            for rs in [sc, scx] {
                assert!(rs.iter().all(|(lo, hi)| lo <= hi) && rs.windows(2).all(|w| w[0].1 + 1 < w[1].0), "{}", long);
            }
            n += count(&CharSet(sc.to_vec()));
            all = all.union(&CharSet(sc.to_vec()));
        }
        assert_eq!(n, count(&all));
    }

    #[test]
    fn nesting() {
        let deep = |n: usize| format!("{}a{}", "(".repeat(n), ")".repeat(n));
        assert!(parse(&deep(100)).is_ok());
        assert_eq!(parse(&deep(1_000_000)).unwrap_err().msg, "nested too deeply (at most 200 levels)");
        assert!(parse(&format!("a{}", "*".repeat(100_000))).is_err());
        assert!(parse(&"(a*)".repeat(10_000)).is_ok());
    }

    #[test]
    fn nullable() {
        assert!(parse("a*").unwrap().nullable());
        assert!(parse("a?b?").unwrap().nullable());
        assert!(!parse("a+").unwrap().nullable());
        assert!(parse("a|").unwrap().nullable());
    }
}
