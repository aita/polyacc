//! Regular expressions for token patterns (byte-oriented).
//!
//! Supported syntax:
//!   literal characters (UTF-8 characters become byte sequences), `.`, `[...]`, `[^...]`,
//!   `( )`, `|`, `*`, `+`, `?`, `{n}`, `{n,}`, `{n,m}`,
//!   escapes `\n \t \r \0 \xHH \d \D \w \W \s \S`, and escaped punctuation.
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
                let set = self.escape(false)?;
                Ok(Re::Set(set))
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

    /// Read an escape starting with `\` and return its byte set.
    fn escape(&mut self, in_class: bool) -> Result<ByteSet, ReError> {
        let lo = self.i;
        self.i += 1;
        let Some(c) = self.peek() else {
            return Err(self.error(lo, lo + 1, "trailing `\\`"));
        };
        self.i += 1;
        let digit = ByteSet::range(b'0', b'9');
        let word = digit.union(&ByteSet::range(b'a', b'z')).union(&ByteSet::range(b'A', b'Z')).union(&ByteSet::single(b'_'));
        let mut space = ByteSet::empty();
        for b in [b' ', b'\t', b'\n', b'\r', 0x0b, 0x0c] {
            space.insert(b);
        }
        Ok(match c {
            b'n' => ByteSet::single(b'\n'),
            b't' => ByteSet::single(b'\t'),
            b'r' => ByteSet::single(b'\r'),
            b'0' => ByteSet::single(0),
            b'd' => digit,
            b'D' => digit.complement(),
            b'w' => word,
            b'W' => word.complement(),
            b's' => space,
            b'S' => space.complement(),
            b'x' => {
                let h = self.s.get(self.i..self.i + 2).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
                match h {
                    Some(v) => {
                        self.i += 2;
                        ByteSet::single(v)
                    }
                    None => return Err(self.error(lo, self.i + 2, "expected two hex digits after `\\x`")),
                }
            }
            c if c.is_ascii_punctuation() => ByteSet::single(c),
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
        let mut set = ByteSet::empty();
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
            let (single, s) = self.class_atom()?;
            // Range a-z
            if let Some(a) = single {
                if self.peek() == Some(b'-') && self.s.get(self.i + 1).map_or(false, |&n| n != b']') {
                    self.i += 1;
                    let (b, _) = self.class_atom()?;
                    let Some(b) = b else {
                        return Err(self.error(item_lo, self.i, "a range end must be a single character"));
                    };
                    if b < a {
                        return Err(self.error(item_lo, self.i, "invalid range: start is greater than end"));
                    }
                    set = set.union(&ByteSet::range(a, b));
                    continue;
                }
            }
            set = set.union(&s);
        }
        if negate {
            set = set.complement();
        }
        if set.is_empty() {
            return Err(self.error(lo, self.i, "character class matches nothing"));
        }
        Ok(Re::Set(set))
    }

    /// One item in a character class. Also returns the byte if it is a single byte.
    fn class_atom(&mut self) -> Result<(Option<u8>, ByteSet), ReError> {
        let c = self.peek().unwrap();
        if c == b'\\' {
            let lo = self.i;
            let s = self.escape(true)?;
            // A single-byte escape can be used as a range endpoint.
            let single = (0..=255u8).filter(|b| s.contains(*b)).collect::<Vec<_>>();
            let one = if single.len() == 1 { Some(single[0]) } else { None };
            let _ = lo;
            return Ok((one, s));
        }
        if c >= 0x80 {
            return Err(self.error(self.i, self.i + 1, "non-ASCII characters in a character class are not supported yet"));
        }
        self.i += 1;
        Ok((Some(c), ByteSet::single(c)))
    }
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
    }

    #[test]
    fn nullable() {
        assert!(parse("a*").unwrap().nullable());
        assert!(parse("a?b?").unwrap().nullable());
        assert!(!parse("a+").unwrap().nullable());
        assert!(parse("a|").unwrap().nullable());
    }
}
