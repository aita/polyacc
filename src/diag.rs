//! Collecting and rendering diagnostics (errors and warnings).

use crate::span::{SourceFile, Span};
use std::borrow::Cow;
use std::fmt::Write;

/// How a character is shown if it cannot go to a terminal as it is: control characters (C0 but
/// tab and newline, DEL, C1), which a terminal obeys, and those that change the order or the lines
/// of the text around them.
fn escape(c: char) -> Option<String> {
    match c {
        '\t' | '\n' => None,
        '\0'..='\x1F' | '\x7F' => Some(format!("\\x{:02x}", c as u32)),
        '\u{80}'..='\u{9F}' | '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => Some(format!("\\u{{{:x}}}", c as u32)),
        _ => None,
    }
}

/// Text from a spec or an input as it may be printed in a message: see `escape`.
pub fn visible(s: &str) -> Cow<'_, str> {
    if s.chars().all(|c| escape(c).is_none()) {
        return Cow::Borrowed(s);
    }
    Cow::Owned(s.chars().map(|c| escape(c).unwrap_or_else(|| c.to_string())).collect())
}

/// `eprintln!` for the messages of the command line, with text from specs and inputs in them
#[doc(hidden)]
#[macro_export]
macro_rules! report {
    ($($arg:tt)*) => { eprintln!("{}", $crate::diag::visible(&format!($($arg)*))) };
}

/// The columns a character takes in a terminal
fn columns(c: char) -> usize {
    if let Some(e) = escape(c) {
        return e.len();
    }
    if c.is_ascii() {
        return 1;
    }
    let is = |p: &str| crate::lexgen::regex::CharSet::property(p).unwrap().contains(c as u32);
    match c as u32 {
        0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F | 0xFF01..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD => 2,
        _ if is("Mn") || is("Me") => 0,
        _ => 1,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub span: Span,
    pub message: String,
    /// Secondary locations with notes (e.g. "first defined here").
    pub labels: Vec<(Span, String)>,
    pub notes: Vec<String>,
}

impl Diagnostic {
    pub fn error(span: Span, message: impl Into<String>) -> Self {
        Diagnostic { severity: Severity::Error, span, message: message.into(), labels: vec![], notes: vec![] }
    }

    pub fn warning(span: Span, message: impl Into<String>) -> Self {
        Diagnostic { severity: Severity::Warning, span, message: message.into(), labels: vec![], notes: vec![] }
    }

    pub fn label(mut self, span: Span, msg: impl Into<String>) -> Self {
        self.labels.push((span, msg.into()));
        self
    }

    pub fn note(mut self, msg: impl Into<String>) -> Self {
        self.notes.push(msg.into());
        self
    }
}

#[derive(Default, Debug)]
pub struct Diagnostics {
    pub items: Vec<Diagnostic>,
}

impl Diagnostics {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a diagnostic, unless the same one is already there (the instances of a parameterized
    /// rule would report a problem in its body once each)
    pub fn push(&mut self, d: Diagnostic) {
        if !self.items.contains(&d) {
            self.items.push(d);
        }
    }

    pub fn error(&mut self, span: Span, msg: impl Into<String>) {
        self.push(Diagnostic::error(span, msg));
    }

    pub fn warning(&mut self, span: Span, msg: impl Into<String>) {
        self.push(Diagnostic::warning(span, msg));
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.items.iter().filter(|d| d.severity == Severity::Error).count()
    }

    pub fn warning_count(&self) -> usize {
        self.items.iter().filter(|d| d.severity == Severity::Warning).count()
    }

    /// Sort by location (ties keep emission order).
    pub fn sort(&mut self) {
        self.items.sort_by_key(|d| d.span.lo);
    }
}

fn sev_str(s: Severity) -> &'static str {
    match s {
        Severity::Error => "error",
        Severity::Warning => "warning",
    }
}

/// One-line format: `file:line:col: error: message`. Used for test expectations.
pub fn render_short(file: &SourceFile, d: &Diagnostic) -> String {
    let (l, c) = file.line_col(d.span.lo);
    let name = &file.at(d.span.lo).name;
    let mut s = format!("{}:{}:{}: {}: {}", name, l, c, sev_str(d.severity), d.message);
    for (sp, m) in &d.labels {
        let (l, c) = file.line_col(sp.lo);
        let other = &file.at(sp.lo).name;
        let _ = if other == name { write!(s, "\n  {}:{}: {}", l, c, m) } else { write!(s, "\n  {}:{}:{}: {}", other, l, c, m) };
    }
    for n in &d.notes {
        let _ = write!(s, "\n  note: {}", n);
    }
    visible(&s).into_owned()
}

/// Human-readable format (with the source line excerpt and a caret).
pub fn render(file: &SourceFile, d: &Diagnostic) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "{}: {}", sev_str(d.severity), d.message);
    snippet(&mut out, file, d.span, None);
    for (sp, m) in &d.labels {
        snippet(&mut out, file, *sp, Some(m));
    }
    for n in &d.notes {
        let _ = writeln!(out, "   = note: {}", n);
    }
    visible(&out).into_owned()
}

fn snippet(out: &mut String, file: &SourceFile, span: Span, label: Option<&String>) {
    let file = file.at(span.lo);
    let (line, col) = file.line_col(span.lo);
    let (eline, ecol) = file.line_col(span.hi);
    let _ = writeln!(out, "  --> {}:{}:{}", file.name, line, col);
    let text = file.line_text(line);
    let gutter = line.to_string().len();
    let end = if eline == line { ecol } else { usize::MAX };
    let width = text.chars().take(end - 1).skip(col - 1).map(columns).sum::<usize>().max(1);
    let _ = writeln!(out, "{:>g$} |", "", g = gutter);
    let _ = writeln!(out, "{} | {}", line, text);
    let prefix: String = text
        .chars()
        .take(col - 1)
        .map(|ch| if ch == '\t' { "\t".to_string() } else { " ".repeat(columns(ch)) })
        .collect();
    let _ = write!(out, "{:>g$} | {}{}", "", prefix, "^".repeat(width), g = gutter);
    if let Some(l) = label {
        let _ = write!(out, " {}", l);
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert!(matches!(visible("a\tb\n é"), Cow::Borrowed(_)));
        assert_eq!(visible("\x1b[31m\r\x7f\u{9b}\u{202e}\u{2066}x"), "\\x1b[31m\\x0d\\x7f\\u{9b}\\u{202e}\\u{2066}x");
    }

    /// The caret stays under the text it points at, whatever is before it
    #[test]
    fn carets() {
        let caret = |before: &str, at: &str| {
            let src = format!("{}{} rest", before, at);
            let file = SourceFile::new("f", src.as_str());
            let text = render(&file, &Diagnostic::error(Span::new(before.len(), before.len() + at.len()), "m\u{1b}"));
            assert!(!text.contains(|c| escape(c).is_some()));
            let lines: Vec<&str> = text.lines().collect();
            (lines[3].to_string(), lines[4].to_string())
        };
        assert_eq!(caret("ab ", "cd"), ("1 | ab cd rest".into(), "  |    ^^".into()));
        assert_eq!(caret("\x1b[1m\t", "cd"), ("1 | \\x1b[1m\tcd rest".into(), "  |        \t^^".into()));
        assert_eq!(caret("\u{202e}", "\u{7}"), ("1 | \\u{202e}\\x07 rest".into(), "  |         ^^^^".into()));
        assert_eq!(caret("変数 e\u{301}", "値x"), ("1 | 変数 e\u{301}値x rest".into(), "  |       ^^^".into()));
    }
}
