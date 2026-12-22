//! Regular expressions for token patterns, matched on bytes.
//!
//! Supported syntax:
//!   literal characters (UTF-8 characters become byte sequences), `.`, `[...]`, `[^...]`,
//!   `( )`, `|`, `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`,
//!   escapes `\n \t \r \0 \xHH \u{H...} \d \D \w \W \s \S \p{..} \P{..}`, and escaped punctuation.
//! A class with only ASCII in it is a set of bytes (`[^"]` matches any byte but `"`). A class with
//! a non-ASCII character, `\u{...}` or `\p{...}` in it is a set of characters, matched as their
//! UTF-8 encodings, and so are `\p{...}`, `\P{...}` outside classes.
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
    Set(ByteSet),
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

    /// Whether it can match the empty string.
    pub fn nullable(&self) -> bool {
        match self {
            Re::Epsilon => true,
            Re::Set(_) => false,
            Re::Concat(v) => v.iter().all(|r| r.nullable()),
            Re::Alt(v) => v.iter().any(|r| r.nullable()),
            Re::Star(_) | Re::Opt(_) => true,
            Re::Plus(r) => r.nullable(),
            Re::Repeat(r, min, _) => *min == 0 || r.nullable(),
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

pub fn parse(src: &str) -> Result<Re, ReError> {
    let mut p = ReParser { s: src.as_bytes(), src, i: 0 };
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
}

impl<'a> ReParser<'a> {
    fn error(&self, lo: usize, hi: usize, msg: impl Into<String>) -> ReError {
        ReError { lo, hi: hi.min(self.s.len()).max(lo), msg: msg.into() }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }

    fn alt(&mut self) -> Result<Re, ReError> {
        let mut alts = vec![self.concat()?];
        while self.peek() == Some(b'|') {
            self.i += 1;
            alts.push(self.concat()?);
        }
        Ok(if alts.len() == 1 { alts.pop().unwrap() } else { Re::Alt(alts) })
    }

    fn concat(&mut self) -> Result<Re, ReError> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if c == b'|' || c == b')' {
                break;
            }
            items.push(self.repeat()?);
        }
        Ok(match items.len() {
            0 => Re::Epsilon,
            1 => items.pop().unwrap(),
            _ => Re::Concat(items),
        })
    }

    fn repeat(&mut self) -> Result<Re, ReError> {
        let start = self.i;
        let mut r = self.atom()?;
        loop {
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
                    if min > MAX_REPEAT || max.map_or(false, |m| m > MAX_REPEAT) {
                        return Err(self.error(lo, self.i, format!("repetition count must be at most {}", MAX_REPEAT)));
                    }
                    r = Re::Repeat(Box::new(r), min, max);
                }
                _ => break,
            }
            let _ = start;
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
                let r = self.alt()?;
                if self.peek() != Some(b')') {
                    return Err(self.error(lo, lo + 1, "unclosed `(`"));
                }
                self.i += 1;
                Ok(r)
            }
            b'[' => self.class(),
            b'.' => {
                self.i += 1;
                Ok(Re::Set(ByteSet::single(b'\n').complement()))
            }
            b'*' | b'+' | b'?' | b'{' => Err(self.error(lo, lo + 1, format!("`{}` has nothing to repeat", c as char))),
            b'^' | b'$' => Err(self.error(lo, lo + 1, format!("anchors are not supported; escape it as `\\{}`", c as char))),
            b'\\' => {
                let a = self.escape(false)?;
                Ok(match (a.bytes, a.chars) {
                    (Some(b), _) => Re::Set(b),
                    (None, Some(cs)) => cs.to_utf8(),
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
        // The class letters are ASCII-only, as before; their complements are complements over
        // bytes, or over code points in a class that has Unicode in it.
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
                let h = self.s.get(self.i..self.i + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) if v < 0x80 => {
                        self.i += 2;
                        Atom::ascii(v)
                    }
                    Some(v) => {
                        // A raw byte: no character of its own in a class with Unicode in it
                        self.i += 2;
                        Atom { bytes: Some(ByteSet::single(v)), chars: None, single: None }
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
                let v = std::str::from_utf8(&self.s[start..close]).ok().filter(|h| !h.is_empty() && h.len() <= 6).and_then(|h| u32::from_str_radix(h, 16).ok());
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
                    let mut msg = format!("unknown Unicode property `{}`", name);
                    if let Some(k) = CharSet::property_names().find(|k| k.eq_ignore_ascii_case(name)) {
                        msg += &format!("; did you mean `{}`?", k);
                    }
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
                    if y < x {
                        return Err(self.error(item_lo, self.i, "invalid range: start is greater than end"));
                    }
                    let chars = CharSet::range(x, y);
                    let bytes = if y < 0x80 { Some(ByteSet::range(x as u8, y as u8)) } else { None };
                    items.push((Atom { bytes, chars: Some(chars), single: None }, item_lo, self.i));
                    continue;
                }
            }
            items.push((a, item_lo, self.i));
        }
        if items.iter().all(|(a, _, _)| a.bytes.is_some()) {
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
        // A class of characters, matched as their UTF-8 encodings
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
        Ok(set.to_utf8())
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
    /// The code point, if it is a single character (a range endpoint)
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
    /// `Uppercase_Letter`, ...), `XID_Start`, `XID_Continue`, `White_Space` or `Any`
    pub fn property(name: &str) -> Option<CharSet> {
        if name == "Any" {
            return Some(CharSet::range(0, MAX_CHAR));
        }
        let name = LONG_NAMES.iter().find(|(long, _)| *long == name).map_or(name, |(_, short)| short);
        super::unicode::PROPERTIES.iter().find(|(k, _)| *k == name).map(|(_, r)| CharSet(r.to_vec()))
    }

    pub fn property_names() -> impl Iterator<Item = &'static str> {
        super::unicode::PROPERTIES.iter().map(|(k, _)| *k).chain(LONG_NAMES.iter().map(|(k, _)| *k)).chain(["Any"])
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

    /// The UTF-8 encodings of the members: byte-range sequences, merged into a trie on their
    /// common prefixes so that the automaton stays small.
    pub fn to_utf8(&self) -> Re {
        let mut seqs = Vec::new();
        for &(lo, hi) in &self.0 {
            utf8_sequences(lo, hi, &mut seqs);
        }
        trie(&seqs.iter().map(|s| &s[..]).collect::<Vec<_>>())
    }
}

/// An alternation of byte-range sequences, sharing equal leading ranges. `seqs` is in order of
/// first ranges, as `utf8_sequences` makes them from sorted ranges.
fn trie(seqs: &[&[(u8, u8)]]) -> Re {
    let mut alts: Vec<Re> = Vec::new();
    let mut i = 0;
    while i < seqs.len() {
        let head = seqs[i][0];
        let mut j = i;
        while j < seqs.len() && seqs[j][0] == head {
            j += 1;
        }
        let set = Re::Set(ByteSet::range(head.0, head.1));
        let rests: Vec<&[(u8, u8)]> = seqs[i..j].iter().map(|s| &s[1..]).filter(|s| !s.is_empty()).collect();
        alts.push(if rests.is_empty() { set } else { Re::Concat(vec![set, trie(&rests)]) });
        i = j;
    }
    if alts.len() == 1 {
        alts.pop().unwrap()
    } else {
        Re::Alt(alts)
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
        assert!(parse(r"\p{Letter}").is_ok());
        assert_eq!(parse(r"\p{Letters}").unwrap_err().msg, "unknown Unicode property `Letters`");
        assert_eq!(parse(r"\p{lu}").unwrap_err().msg, "unknown Unicode property `lu`; did you mean `Lu`?");
        assert!(parse(r"[\xFFα]").unwrap_err().msg.starts_with("a byte above"));
        assert!(parse(r"\u{D800}").is_err());
        assert!(parse(r"\u{110000}").is_err());
    }

    #[test]
    fn nullable() {
        assert!(parse("a*").unwrap().nullable());
        assert!(parse("a?b?").unwrap().nullable());
        assert!(!parse("a+").unwrap().nullable());
        assert!(parse("a|").unwrap().nullable());
    }
}
