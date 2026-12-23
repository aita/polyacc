//! JSON output of interpreter values (`polyacc run --json`).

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
        self.write(&mut out, None, 0);
        out
    }

    /// The value with one array item or object member per line, indented by two spaces.
    /// Arrays and objects nested at most two deep that fit in 80 columns stay on one line.
    pub fn pretty(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, Some(80), 0);
        out
    }

    fn write(&self, out: &mut String, width: Option<usize>, depth: usize) {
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
                let inline = self.inline(width, depth);
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        if inline && width.is_some() {
                            out.push(' ');
                        }
                    }
                    if !inline {
                        newline(out, depth + 1);
                    }
                    x.write(out, width, depth + 1);
                }
                if !inline {
                    newline(out, depth);
                }
                out.push(']');
            }
            Json::Object(fs) => {
                let inline = self.inline(width, depth);
                out.push('{');
                for (i, (k, v)) in fs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                        if inline && width.is_some() {
                            out.push(' ');
                        }
                    }
                    if !inline {
                        newline(out, depth + 1);
                    }
                    string(out, k);
                    out.push(':');
                    if width.is_some() {
                        out.push(' ');
                    }
                    v.write(out, width, depth + 1);
                }
                if !inline {
                    newline(out, depth);
                }
                out.push('}');
            }
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Json::Array(xs) => xs.is_empty(),
            Json::Object(fs) => fs.is_empty(),
            _ => false,
        }
    }

    /// Whether an array or object is written on one line.
    fn inline(&self, width: Option<usize>, depth: usize) -> bool {
        let Some(w) = width else { return true };
        // At most two levels of nesting (`{"ctor": "Leaf", "args": [2]}`), if it fits
        fn levels(j: &Json) -> usize {
            match j {
                Json::Array(xs) => 1 + xs.iter().map(levels).max().unwrap_or(0),
                Json::Object(fs) => 1 + fs.iter().map(|(_, v)| levels(v)).max().unwrap_or(0),
                _ => 0,
            }
        }
        levels(self) <= 2 && depth * 2 + self.compact().len() <= w
    }
}

fn newline(out: &mut String, depth: usize) {
    out.push('\n');
    for _ in 0..depth {
        out.push_str("  ");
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
