//! The comments of a spec, found between the lexer's tokens.

use crate::lexer::Token;

#[derive(Clone, Debug)]
pub struct Comment {
    pub lo: usize,
    pub hi: usize,
    /// The comment as written, without trailing spaces on its lines
    pub text: String,
    /// Nothing but spaces precedes it on its line
    pub own_line: bool,
    /// A blank line separates it from the code or comment before it
    pub blank_before: bool,
}

/// Comments in source order. Comments sit in the gaps between tokens, so strings and regexes
/// that contain `//` are never mistaken for comments.
pub fn collect(src: &str, toks: &[Token]) -> Vec<Comment> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut gap_lo = 0;
    for t in toks {
        let gap_hi = t.span.lo as usize;
        let mut i = gap_lo;
        // End of the last code or comment, for blank lines
        let mut prev_end = gap_lo;
        while i < gap_hi {
            if b[i] == b'/' && i + 1 < gap_hi && (b[i + 1] == b'/' || b[i + 1] == b'*') {
                let lo = i;
                if b[i + 1] == b'/' {
                    while i < gap_hi && b[i] != b'\n' {
                        i += 1;
                    }
                } else {
                    let mut depth = 0;
                    while i < gap_hi {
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
                }
                let line_start = src[..lo].rfind('\n').map_or(0, |p| p + 1);
                let own_line = src[line_start..lo].trim().is_empty();
                let blank_before = prev_end > 0 && src[prev_end..lo].matches('\n').count() >= 2;
                let text = src[lo..i].split('\n').map(|l| l.trim_end()).collect::<Vec<_>>().join("\n");
                out.push(Comment { lo, hi: i, text, own_line, blank_before });
                prev_end = i;
            } else {
                i += 1;
            }
        }
        gap_lo = t.span.hi as usize;
    }
    out
}
