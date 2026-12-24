//! JSON output of interpreter values (`polypact run --json`).

use std::fmt::Write;

/// A JSON value. Objects keep their keys in insertion order.
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn obj(fields: Vec<(&str, Json)>) -> Json {
        Json::Object(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    /// The value on one line.
    pub fn compact(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, None);
        out
    }

    /// The value laid out in 100 columns, indented by two spaces (see `pretty_with`).
    pub fn pretty(&self) -> String {
        self.pretty_with(&Layout::default())
    }

    /// As `pretty`, indented by `indent` spaces per level; `pretty_indent(0)` is `compact()`.
    pub fn pretty_indent(&self, indent: usize) -> String {
        self.pretty_with(&Layout { indent, ..Layout::default() })
    }

    /// The value laid out by `l`: an array or object stays on one line if it fits within the
    /// width from where it starts; otherwise each item or member goes on its own line, indented
    /// by `l.indent` spaces per level (with `l.fill`, an array of numbers, strings, booleans and
    /// nulls fills its lines instead). Indent 0 puts everything on one line.
    pub fn pretty_with(&self, l: &Layout) -> String {
        let mut out = String::new();
        self.write(&mut out, (l.indent > 0).then_some(l));
        out
    }

    fn write(&self, out: &mut String, l: Option<&Layout>) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Int(n) => {
                let _ = write!(out, "{}", n);
            }
            Json::Float(f) => {
                if f.is_finite() {
                    let s = format!("{:?}", f);
                    out.push_str(&s);
                } else {
                    // JSON has no infinities or NaN
                    string(out, if f.is_nan() { "nan" } else if *f > 0.0 { "inf" } else { "-inf" });
                }
            }
            Json::Str(s) => string(out, s),
            _ if self.is_empty() => out.push_str(if matches!(self, Json::Array(_)) { "[]" } else { "{}" }),
            Json::Array(xs) => {
                let Some(l) = l.filter(|l| !self.fits(l.width.saturating_sub(column(out)))) else {
                    // On one line; with a layout, a space after each comma
                    out.push('[');
                    for (i, x) in xs.iter().enumerate() {
                        if i > 0 {
                            out.push_str(if l.is_some() { ", " } else { "," });
                        }
                        x.write(out, l);
                    }
                    out.push(']');
                    return;
                };
                let inner = indent_of(out) + l.indent;
                out.push('[');
                if l.fill && xs.iter().all(|x| !matches!(x, Json::Array(_) | Json::Object(_))) {
                    newline(out, inner);
                    for (i, x) in xs.iter().enumerate() {
                        let item = x.compact();
                        if i > 0 {
                            out.push(',');
                            if column(out) + 1 + item.chars().count() + 1 > l.width {
                                newline(out, inner);
                            } else {
                                out.push(' ');
                            }
                        }
                        out.push_str(&item);
                    }
                } else {
                    for (i, x) in xs.iter().enumerate() {
                        if i > 0 {
                            out.push(',');
                        }
                        newline(out, inner);
                        x.write(out, Some(l));
                    }
                }
                newline(out, inner - l.indent);
                out.push(']');
            }
            Json::Object(fs) => {
                let Some(l) = l.filter(|l| !self.fits(l.width.saturating_sub(column(out)))) else {
                    out.push('{');
                    for (i, (k, v)) in fs.iter().enumerate() {
                        if i > 0 {
                            out.push_str(if l.is_some() { ", " } else { "," });
                        }
                        string(out, k);
                        out.push_str(if l.is_some() { ": " } else { ":" });
                        v.write(out, l);
                    }
                    out.push('}');
                    return;
                };
                let inner = indent_of(out) + l.indent;
                out.push('{');
                for (i, (k, v)) in fs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    newline(out, inner);
                    string(out, k);
                    out.push_str(": ");
                    v.write(out, Some(l));
                }
                newline(out, inner - l.indent);
                out.push('}');
            }
        }
    }

    /// Whether the value fits in `budget` characters on one line (with ", " and ": " separators);
    /// stops counting once it is over
    fn fits(&self, budget: usize) -> bool {
        fn len(j: &Json, left: &mut isize) {
            if *left < 0 {
                return;
            }
            match j {
                Json::Array(xs) => {
                    *left -= 2 + 2 * xs.len().saturating_sub(1) as isize;
                    xs.iter().for_each(|x| len(x, left));
                }
                Json::Object(fs) => {
                    *left -= 2 + 2 * fs.len().saturating_sub(1) as isize;
                    for (k, v) in fs {
                        let mut s = String::new();
                        string(&mut s, k);
                        *left -= s.chars().count() as isize + 2;
                        len(v, left);
                    }
                }
                _ => *left -= j.compact().chars().count() as isize,
            }
        }
        let mut left = budget as isize;
        len(self, &mut left);
        left >= 0
    }

    fn is_empty(&self) -> bool {
        match self {
            Json::Array(xs) => xs.is_empty(),
            Json::Object(fs) => fs.is_empty(),
            _ => false,
        }
    }
}

/// How `Json::pretty_with` and `interp::pretty_with` lay out a value that does not fit on one line
#[derive(Clone, Copy, Debug)]
pub struct Layout {
    /// The line width (default 100)
    pub width: usize,
    /// Spaces per nesting level (default 2; 0: everything on one line)
    pub indent: usize,
    /// Fill lines with the items of a list of atoms instead of one item per line (default off;
    /// `polypact ir` turns it on for its tables)
    pub fill: bool,
}

impl Default for Layout {
    fn default() -> Layout {
        Layout { width: 100, indent: 2, fill: false }
    }
}

/// The column (in characters) the output is at
fn column(out: &str) -> usize {
    out[out.rfind('\n').map_or(0, |i| i + 1)..].chars().count()
}

/// The indentation of the output's current line
fn indent_of(out: &str) -> usize {
    out[out.rfind('\n').map_or(0, |i| i + 1)..].chars().take_while(|&c| c == ' ').count()
}

fn newline(out: &mut String, indent: usize) {
    out.push('\n');
    for _ in 0..indent {
        out.push(' ');
    }
}

fn string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
