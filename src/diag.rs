//! Collecting and rendering diagnostics (errors and warnings).

use crate::span::{SourceFile, Span};
use std::fmt::Write;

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
    let mut s = format!("{}:{}:{}: {}: {}", file.name, l, c, sev_str(d.severity), d.message);
    for (sp, m) in &d.labels {
        let (l, c) = file.line_col(sp.lo);
        let _ = write!(s, "\n  {}:{}: {}", l, c, m);
    }
    for n in &d.notes {
        let _ = write!(s, "\n  note: {}", n);
    }
    s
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
    out
}

fn snippet(out: &mut String, file: &SourceFile, span: Span, label: Option<&String>) {
    let (line, col) = file.line_col(span.lo);
    let (eline, ecol) = file.line_col(span.hi);
    let _ = writeln!(out, "  --> {}:{}:{}", file.name, line, col);
    let text = file.line_text(line);
    let gutter = line.to_string().len();
    let width = if eline == line { (ecol.saturating_sub(col)).max(1) } else { (text.chars().count() + 1 - col).max(1) };
    let _ = writeln!(out, "{:>g$} |", "", g = gutter);
    let _ = writeln!(out, "{} | {}", line, text);
    let prefix: String = text
        .chars()
        .take(col - 1)
        .map(|ch| if ch == '\t' { '\t' } else { ' ' })
        .collect();
    let _ = write!(out, "{:>g$} | {}{}", "", prefix, "^".repeat(width), g = gutter);
    if let Some(l) = label {
        let _ = write!(out, " {}", l);
    }
    out.push('\n');
}
