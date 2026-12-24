//! Lexer for `.polypact` spec files.

use crate::diag::Diagnostics;
use crate::span::Span;

/// The keywords of expressions. Those that start a declaration (`rule`, `token`, `type`, ...) are
/// identifiers, and names elsewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kw {
    Let,
    In,
    If,
    Then,
    Else,
    Match,
    With,
    Error,
    True,
    False,
}

impl Kw {
    fn from_str(s: &str) -> Option<Kw> {
        Some(match s {
            "let" => Kw::Let,
            "in" => Kw::In,
            "if" => Kw::If,
            "then" => Kw::Then,
            "else" => Kw::Else,
            "match" => Kw::Match,
            "with" => Kw::With,
            "error" => Kw::Error,
            "true" => Kw::True,
            "false" => Kw::False,
            _ => return None,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    LIdent(String),
    UIdent(String),
    /// String literal with escapes resolved.
    Str(String),
    /// Contents of `/.../`, kept verbatim with escapes unresolved (the regex parser interprets them).
    Regex(String),
    Int(i64),
    Float(f64),
    Kw(Kw),
    /// `%left` and other yacc directives (errors now). Holds just the name.
    Directive(String),
    /// `$loc` etc. Holds just the name.
    Dollar(String),
    Underscore,
    Bar,
    Eq,
    EqEq,
    NotEq,
    AndAnd,
    OrOr,
    Colon,
    /// `:=`
    ColonEq,
    Semi,
    Comma,
    Dot,
    DotDot,
    Bang,
    Lt,
    Gt,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    PlusPlus,
    Plus,
    Minus,
    Star,
    /// `/` after an operand (elsewhere `/` starts a regex)
    Slash,
    /// `%` after an operand or before a space (elsewhere `%name` is a yacc directive)
    Percent,
    Amp,
    Caret,
    Tilde,
    Question,
    At,
    Hash,
    Arrow,
    FatArrow,
    /// Not in the token list: the parser sees it where the layout ends what it reads
    Outdent,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::LIdent(s) | Tok::UIdent(s) => format!("identifier `{}`", s),
            Tok::Str(s) => format!("string {:?}", s),
            Tok::Regex(s) => format!("regex /{}/", s),
            Tok::Int(n) => format!("integer `{}`", n),
            Tok::Float(f) => format!("float `{}`", f),
            Tok::Kw(k) => format!("keyword `{}`", format!("{:?}", k).to_lowercase()),
            Tok::Directive(d) => format!("`%{}`", d),
            Tok::Dollar(d) => format!("`${}`", d),
            Tok::Eof => "end of file".to_string(),
            Tok::Outdent => "the next line".to_string(),
            other => format!("`{}`", punct_str(other)),
        }
    }
}

fn punct_str(t: &Tok) -> &'static str {
    match t {
        Tok::Underscore => "_",
        Tok::Bar => "|",
        Tok::Eq => "=",
        Tok::EqEq => "==",
        Tok::NotEq => "!=",
        Tok::AndAnd => "&&",
        Tok::OrOr => "||",
        Tok::Colon => ":",
        Tok::ColonEq => ":=",
        Tok::DotDot => "..",
        Tok::Bang => "!",
        Tok::Lt => "<",
        Tok::Gt => ">",
        Tok::Semi => ";",
        Tok::Comma => ",",
        Tok::Dot => ".",
        Tok::LParen => "(",
        Tok::RParen => ")",
        Tok::LBrace => "{",
        Tok::RBrace => "}",
        Tok::LBracket => "[",
        Tok::RBracket => "]",
        Tok::PlusPlus => "++",
        Tok::At => "@",
        Tok::Hash => "#",
        Tok::Plus => "+",
        Tok::Minus => "-",
        Tok::Star => "*",
        Tok::Slash => "/",
        Tok::Percent => "%",
        Tok::Amp => "&",
        Tok::Caret => "^",
        Tok::Tilde => "~",
        Tok::Question => "?",
        Tok::Arrow => "->",
        Tok::FatArrow => "=>",
        _ => unreachable!("described above"),
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
    /// Whether it is the first of its line
    pub first: bool,
    /// Its column, from 0 (a tab goes to the next multiple of 8)
    pub col: u32,
}

pub fn lex(src: &str, diags: &mut Diagnostics) -> Vec<Token> {
    let b = src.as_bytes();
    let mut i = 0;
    let mut out = Vec::new();
    let is_ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';

    // Whether the last token is the `skip` of a declaration
    let after_skip = |out: &Vec<Token>| match &out[..] {
        [rest @ .., t] if t.tok == Tok::LIdent("skip".into()) => {
            let line = |t: &Token| b[..t.span.lo as usize].iter().rposition(|&c| c == b'\n').map_or(0, |i| i + 1);
            let at = |t: &Token| t.span.lo as usize == line(t);
            at(t)
                || rest.last().is_some_and(|p| p.tok == Tok::RBracket)
                // In `inside template =`, whose lines are indented
                || b[line(t)..t.span.lo as usize].iter().all(|c| c.is_ascii_whitespace())
                    && rest.iter().rev().find(|t| at(t)).is_some_and(|t| t.tok == Tok::LIdent("inside".into()))
        }
        _ => false,
    };
    // Whether the last token ends an operand, so that `/` and `%` are operators after it
    let after_operand = |out: &Vec<Token>| {
        !after_skip(out) && matches!(
            out.last().map(|t| &t.tok),
            Some(
                Tok::LIdent(_)
                    | Tok::UIdent(_)
                    | Tok::Int(_)
                    | Tok::Float(_)
                    | Tok::Str(_)
                    | Tok::Dollar(_)
                    | Tok::Kw(Kw::True)
                    | Tok::Kw(Kw::False)
                    | Tok::RParen
                    | Tok::RBracket
                    | Tok::RBrace
            )
        )
    };

    while i < b.len() {
        let c = b[i];
        let start = i;
        // Whitespace
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment `// ...`
        if c == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment `/* ... */`, may nest
        if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let mut depth = 0;
            loop {
                if i >= b.len() {
                    diags.error(Span::new(start, start + 2), "unterminated comment");
                    break;
                }
                if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
            continue;
        }
        let push = |out: &mut Vec<Token>, tok: Tok, end: usize| out.push(Token { tok, span: Span::new(start, end), first: false, col: 0 });

        if c.is_ascii_alphabetic() || c == b'_' {
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            let s = &src[start..i];
            let tok = if s == "_" {
                Tok::Underscore
            } else if let Some(k) = Kw::from_str(s) {
                Tok::Kw(k)
            } else if c.is_ascii_uppercase() {
                Tok::UIdent(s.to_string())
            } else {
                Tok::LIdent(s.to_string())
            };
            push(&mut out, tok, i);
            continue;
        }
        if c.is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let mut is_float = false;
            if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
                is_float = true;
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let s = &src[start..i];
            let tok = if is_float {
                Tok::Float(s.parse().unwrap())
            } else {
                match s.parse() {
                    Ok(n) => Tok::Int(n),
                    Err(_) => {
                        diags.error(Span::new(start, i), "integer literal out of range");
                        Tok::Int(0)
                    }
                }
            };
            push(&mut out, tok, i);
            continue;
        }
        if c == b'"' {
            i += 1;
            let mut s = String::new();
            let mut closed = false;
            while i < b.len() {
                let ch = src[i..].chars().next().unwrap();
                if ch == '"' {
                    i += 1;
                    closed = true;
                    break;
                }
                if ch == '\n' {
                    break;
                }
                if ch == '\\' {
                    let esc = src[i + 1..].chars().next();
                    let r = match esc {
                        Some('n') => Some('\n'),
                        Some('t') => Some('\t'),
                        Some('r') => Some('\r'),
                        Some('\\') => Some('\\'),
                        Some('"') => Some('"'),
                        Some('0') => Some('\0'),
                        Some('u') => {
                            // `\u{1F600}`: the number of a character
                            let digits = src[i + 2..].strip_prefix('{').and_then(|r| r.split_once('}')).map(|(d, _)| d);
                            let digits = digits.filter(|d| (1..=6).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_hexdigit()));
                            let ch = digits.and_then(|d| char::from_u32(u32::from_str_radix(d, 16).unwrap()));
                            match (digits, ch) {
                                (Some(d), Some(ch)) => {
                                    s.push(ch);
                                    i += d.len() + 4;
                                }
                                (Some(d), None) => {
                                    diags.error(Span::new(i, i + d.len() + 4), "there is no character with this number");
                                    i += d.len() + 4;
                                }
                                (None, _) => {
                                    diags.error(Span::new(i, i + 2), "expected 1 to 6 hexadecimal digits in braces, as in `\\u{3b1}`");
                                    i += 2;
                                }
                            }
                            continue;
                        }
                        _ => None,
                    };
                    match r {
                        Some(r) => {
                            s.push(r);
                            i += 2;
                        }
                        None => {
                            let w = esc.map(|e| e.len_utf8()).unwrap_or(0);
                            diags.error(Span::new(i, i + 1 + w), "unknown escape sequence in string");
                            i += 1 + w;
                        }
                    }
                    continue;
                }
                s.push(ch);
                i += ch.len_utf8();
            }
            if !closed {
                diags.error(Span::new(start, i), "unterminated string literal");
            }
            push(&mut out, Tok::Str(s), i);
            continue;
        }
        // A yacc directive (an error, reported with a hint): `%name` at the start of a line, or `%prec`
        let directive = c == b'%'
            && b.get(i + 1).is_some_and(|&n| n.is_ascii_alphabetic())
            && (src[i + 1..].starts_with("prec") || src[..i].rsplit('\n').next().is_some_and(|l| l.trim().is_empty()));
        if (c == b'/' || c == b'%') && after_operand(&out) && !directive {
            let tok = if c == b'/' { Tok::Slash } else { Tok::Percent };
            out.push(Token { tok, span: Span::new(start, start + 1), first: false, col: 0 });
            i += 1;
            continue;
        }
        if c == b'/' {
            // Regex literal. Keep its contents verbatim.
            i += 1;
            let mut closed = false;
            let mut in_class = false;
            while i < b.len() && b[i] != b'\n' {
                match b[i] {
                    b'\\' => i += 2,
                    b'[' => {
                        in_class = true;
                        i += 1
                    }
                    b']' => {
                        in_class = false;
                        i += 1
                    }
                    b'/' if !in_class => {
                        closed = true;
                        break;
                    }
                    _ => i += 1,
                }
            }
            // (A `\` may be the last character)
            i = i.min(b.len());
            let end = i;
            let body = src[start + 1..end].to_string();
            if closed {
                i += 1;
            } else {
                diags.error(Span::new(start, end), "unterminated regex literal");
            }
            push(&mut out, Tok::Regex(body), i);
            continue;
        }
        if c == b'%' || c == b'$' {
            i += 1;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            let name = src[start + 1..i].to_string();
            if name.is_empty() && c == b'%' {
                push(&mut out, Tok::Percent, i);
                continue;
            }
            if name.is_empty() {
                diags.error(Span::new(start, i), format!("expected a name after `{}`", c as char));
                continue;
            }
            let tok = if c == b'%' { Tok::Directive(name) } else { Tok::Dollar(name) };
            push(&mut out, tok, i);
            continue;
        }
        let two = |a: u8, bb: u8| c == a && b.get(i + 1) == Some(&bb);
        let (tok, len) = if two(b':', b'=') {
            (Tok::ColonEq, 2)
        } else if two(b'=', b'=') {
            (Tok::EqEq, 2)
        } else if two(b'!', b'=') {
            (Tok::NotEq, 2)
        } else if two(b'.', b'.') {
            (Tok::DotDot, 2)
        } else if two(b'&', b'&') {
            (Tok::AndAnd, 2)
        } else if two(b'|', b'|') {
            (Tok::OrOr, 2)
        } else if two(b'-', b'>') {
            (Tok::Arrow, 2)
        } else if two(b'=', b'>') {
            (Tok::FatArrow, 2)
        } else if two(b'+', b'+') {
            (Tok::PlusPlus, 2)
        } else {
            let t = match c {
                b'|' => Tok::Bar,
                b'=' => Tok::Eq,
                b':' => Tok::Colon,
                b';' => Tok::Semi,
                b',' => Tok::Comma,
                b'.' => Tok::Dot,
                b'(' => Tok::LParen,
                b')' => Tok::RParen,
                b'{' => Tok::LBrace,
                b'}' => Tok::RBrace,
                b'[' => Tok::LBracket,
                b']' => Tok::RBracket,
                b'@' => Tok::At,
                b'#' => Tok::Hash,
                b'!' => Tok::Bang,
                b'<' => Tok::Lt,
                b'>' => Tok::Gt,
                b'+' => Tok::Plus,
                b'-' => Tok::Minus,
                b'*' => Tok::Star,
                b'&' => Tok::Amp,
                b'^' => Tok::Caret,
                b'~' => Tok::Tilde,
                b'?' => Tok::Question,
                _ => {
                    let ch = src[i..].chars().next().unwrap();
                    diags.error(Span::new(i, i + ch.len_utf8()), format!("unexpected character `{}`", ch));
                    i += ch.len_utf8();
                    continue;
                }
            };
            (t, 1)
        };
        i += len;
        push(&mut out, tok, i);
    }
    out.push(Token { tok: Tok::Eof, span: Span::new(b.len(), b.len()), first: false, col: 0 });
    let mut end = 0;
    let (mut at, mut col) = (0, 0);
    for (i, t) in out.iter_mut().enumerate() {
        for c in src[at..t.span.lo as usize].chars() {
            col = match c {
                '\n' => 0,
                '\t' => (col / 8 + 1) * 8,
                _ => col + 1,
            };
        }
        (at, t.col) = (t.span.lo as usize, col);
        t.first = i == 0 || b[end..t.span.lo as usize].contains(&b'\n');
        end = t.span.hi as usize;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> Vec<Tok> {
        let mut d = Diagnostics::new();
        let t = lex(s, &mut d);
        assert!(!d.has_errors(), "{:?}", d);
        t.into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn basic() {
        assert_eq!(
            toks("rule e = | n=NUM { Num(n) } /* c /* nested */ */ // line\n%left \"+\"\nskip /[0-9]+/ $loc skip / a != b ++ c[x, ..y] List<T> !true"),
            vec![
                Tok::LIdent("rule".into()),
                Tok::LIdent("e".into()),
                Tok::Eq,
                Tok::Bar,
                Tok::LIdent("n".into()),
                Tok::Eq,
                Tok::UIdent("NUM".into()),
                Tok::LBrace,
                Tok::UIdent("Num".into()),
                Tok::LParen,
                Tok::LIdent("n".into()),
                Tok::RParen,
                Tok::RBrace,
                Tok::Directive("left".into()),
                Tok::Str("+".into()),
                Tok::LIdent("skip".into()),
                Tok::Regex("[0-9]+".into()),
                Tok::Dollar("loc".into()),
                // Not a declaration here, but a name, and a division
                Tok::LIdent("skip".into()),
                Tok::Slash,
                Tok::LIdent("a".into()),
                Tok::NotEq,
                Tok::LIdent("b".into()),
                Tok::PlusPlus,
                Tok::LIdent("c".into()),
                Tok::LBracket,
                Tok::LIdent("x".into()),
                Tok::Comma,
                Tok::DotDot,
                Tok::LIdent("y".into()),
                Tok::RBracket,
                Tok::UIdent("List".into()),
                Tok::Lt,
                Tok::UIdent("T".into()),
                Tok::Gt,
                Tok::Bang,
                Tok::Kw(Kw::True),
                Tok::Eof
            ]
        );
    }

    /// A file may end anywhere, in an escape too
    #[test]
    fn prefixes() {
        let src = r#"token A = /a[^\/]\é/ -> "\u{1F600}\é\"" /* /* */ */ %prec $x $error :: 'x' 0x1f 1.5e+3 #[a] // é"#;
        for (i, _) in src.char_indices().chain([(src.len(), ' ')]) {
            let toks = lex(&src[..i], &mut Diagnostics::new());
            assert!(toks.windows(2).all(|t| t[0].span.hi <= t[1].span.lo) && toks.last().unwrap().span.lo as usize == i, "{}", &src[..i]);
        }
    }

    #[test]
    fn regex_with_slash_in_class() {
        assert_eq!(toks(r"skip /[^/]\/x/"), vec![Tok::LIdent("skip".into()), Tok::Regex(r"[^/]\/x".into()), Tok::Eof]);
    }

    #[test]
    fn operators_regexes_and_directives() {
        use Tok::*;
        // `/` and `%` after an operand are operators; elsewhere `/` starts a regex
        assert_eq!(
            toks("a / b % (c) /2/ x %d"),
            vec![LIdent("a".into()), Slash, LIdent("b".into()), Percent, LParen, LIdent("c".into()), RParen, Slash, Int(2), Slash, LIdent("x".into()), Percent, LIdent("d".into()), Eof]
        );
        assert_eq!(toks("= /a/"), vec![Eq, Regex("a".into()), Eof]);
        // `%name` at the start of a line, and `%prec`, are directives
        assert_eq!(toks("x\n  %left y %prec"), vec![LIdent("x".into()), Directive("left".into()), LIdent("y".into()), Directive("prec".into()), Eof]);
        assert_eq!(toks("+-*&^~?<<>>->"), vec![Plus, Minus, Star, Amp, Caret, Tilde, Question, Lt, Lt, Gt, Gt, Arrow, Eof]);
    }
}
