//! A small Wadler-style document algebra and its renderer.
//!
//! A [`Doc`] describes text with optional line breaks: a [`Doc::Group`] is laid out on one line
//! ("flat") if it fits in the remaining width, and otherwise its [`Doc::Line`]s become newlines
//! indented by the enclosing [`Doc::Nest`]s ("broken"). Inner groups decide on their own, so a
//! long expression breaks at its outermost groups first.
//!
//! Two additions serve the formatter's alignment rules:
//! - [`Doc::PadTo`] pads the current line with spaces up to a column (the `{` of rule actions);
//! - [`Doc::Trailing`] is a trailing `//` comment. It is kept aside while rendering, and
//!   [`render`] then aligns the trailing comments of each alignment block in one column.

/// Layout mode of the commands on the renderer's stack.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Flat,
    Break,
}

#[derive(Clone, Debug)]
pub enum Doc {
    Nil,
    /// Text without newlines
    Text(String),
    /// A space when flat, a newline when broken
    Line,
    /// Nothing when flat, a newline when broken
    SoftLine,
    /// Always a newline; the enclosing groups are broken
    HardLine,
    /// Indent the newlines inside by this much more
    Nest(usize, Box<Doc>),
    /// Indent the newlines inside to the column where this starts
    Align(Box<Doc>),
    Group(Box<Doc>),
    /// (broken, flat): the first if the enclosing group is broken
    IfBreak(Box<Doc>, Box<Doc>),
    /// Spaces up to this column (none if the line is already that long)
    PadTo(usize),
    /// A trailing comment, aligned with the others of the same block; a newline follows it
    Trailing(String, usize),
    /// Text whose newlines are kept verbatim, without indentation (block comments)
    Raw(String),
    Concat(Vec<Doc>),
}

pub fn text(s: impl Into<String>) -> Doc {
    Doc::Text(s.into())
}

pub fn concat(ds: Vec<Doc>) -> Doc {
    Doc::Concat(ds)
}

pub fn group(d: Doc) -> Doc {
    Doc::Group(Box::new(d))
}

pub fn nest(n: usize, d: Doc) -> Doc {
    Doc::Nest(n, Box::new(d))
}

pub fn align(d: Doc) -> Doc {
    Doc::Align(Box::new(d))
}

pub fn if_break(broken: Doc, flat: Doc) -> Doc {
    Doc::IfBreak(Box::new(broken), Box::new(flat))
}

/// `ds` separated by `sep`
pub fn join(ds: Vec<Doc>, sep: Doc) -> Doc {
    let mut out = Vec::with_capacity(ds.len() * 2);
    for (i, d) in ds.into_iter().enumerate() {
        if i > 0 {
            out.push(sep.clone());
        }
        out.push(d);
    }
    Doc::Concat(out)
}

pub fn width(s: &str) -> usize {
    s.chars().count()
}

impl Doc {
    /// The width of the document laid out flat, or None if it cannot be flat (it has a hard
    /// line break, a trailing comment or a multi-line raw text).
    pub fn flat_width(&self) -> Option<usize> {
        Some(match self {
            Doc::Nil | Doc::SoftLine | Doc::PadTo(_) => 0,
            Doc::Text(s) => width(s),
            Doc::Line => 1,
            Doc::HardLine | Doc::Trailing(..) => return None,
            Doc::Raw(s) if s.contains('\n') => return None,
            Doc::Raw(s) => width(s),
            Doc::Nest(_, d) | Doc::Align(d) | Doc::Group(d) => d.flat_width()?,
            Doc::IfBreak(_, f) => f.flat_width()?,
            Doc::Concat(ds) => {
                let mut n = 0;
                for d in ds {
                    n += d.flat_width()?;
                }
                n
            }
        })
    }

    /// The width of the first line when every group is broken: what any layout puts on the
    /// first line at least.
    pub fn head_width(&self) -> usize {
        fn go(d: &Doc, n: &mut usize) -> bool {
            match d {
                Doc::Nil | Doc::PadTo(_) => false,
                Doc::Text(s) => {
                    *n += width(s);
                    false
                }
                Doc::Line | Doc::SoftLine | Doc::HardLine | Doc::Trailing(..) => true,
                Doc::Raw(s) => {
                    *n += width(s.split('\n').next().unwrap_or(""));
                    s.contains('\n')
                }
                Doc::Nest(_, d) | Doc::Align(d) | Doc::Group(d) => go(d, n),
                Doc::IfBreak(b, _) => go(b, n),
                Doc::Concat(ds) => ds.iter().any(|d| go(d, n)),
            }
        }
        let mut n = 0;
        go(self, &mut n);
        n
    }

    /// The document laid out flat, if it can be.
    pub fn flat_text(&self) -> Option<String> {
        fn go(d: &Doc, out: &mut String) -> Option<()> {
            match d {
                Doc::Nil | Doc::SoftLine | Doc::PadTo(_) => {}
                Doc::Text(s) => out.push_str(s),
                Doc::Line => out.push(' '),
                Doc::HardLine | Doc::Trailing(..) => return None,
                Doc::Raw(s) if s.contains('\n') => return None,
                Doc::Raw(s) => out.push_str(s),
                Doc::Nest(_, d) | Doc::Align(d) | Doc::Group(d) => go(d, out)?,
                Doc::IfBreak(_, f) => go(f, out)?,
                Doc::Concat(ds) => {
                    for d in ds {
                        go(d, out)?;
                    }
                }
            }
            Some(())
        }
        let mut s = String::new();
        go(self, &mut s).map(|_| s)
    }
}

/// A rendered line: its code and its trailing comment (with the comment's alignment block).
struct OutLine {
    code: String,
    comment: Option<(usize, String)>,
}

struct Renderer {
    width: usize,
    lines: Vec<OutLine>,
    cur: String,
    /// Width of `cur` in characters
    cur_width: usize,
    /// Indentation of the current line, written with its first text
    pending: Option<usize>,
    comment: Option<(usize, String)>,
}

impl Renderer {
    fn col(&self) -> usize {
        if self.cur.is_empty() {
            self.pending.unwrap_or(0)
        } else {
            self.cur_width
        }
    }

    fn newline(&mut self, indent: usize) {
        let code = std::mem::take(&mut self.cur).trim_end().to_string();
        self.lines.push(OutLine { code, comment: self.comment.take() });
        self.cur_width = 0;
        self.pending = Some(indent);
    }

    fn write(&mut self, s: &str, indent: usize) {
        if s.is_empty() {
            return;
        }
        // Nothing may follow a trailing comment on its line
        if self.comment.is_some() {
            self.newline(indent);
        }
        if self.cur.is_empty() {
            if let Some(n) = self.pending.take() {
                self.cur.push_str(&" ".repeat(n));
                self.cur_width = n;
            }
        }
        self.cur.push_str(s);
        self.cur_width += width(s);
    }

    /// Whether the first line of `first` (flat) followed by `rest` fits in `rem` columns.
    fn fits(&self, first: &Doc, rest: &[(usize, Mode, &Doc)]) -> bool {
        let mut col = self.col();
        let mut stack: Vec<(Mode, &Doc)> = vec![(Mode::Flat, first)];
        let mut ri = rest.len();
        loop {
            if col > self.width {
                return false;
            }
            let (m, d) = match stack.pop() {
                Some(x) => x,
                None => {
                    if ri == 0 {
                        return true;
                    }
                    ri -= 1;
                    (rest[ri].1, rest[ri].2)
                }
            };
            match d {
                Doc::Nil => {}
                Doc::Text(s) => col += width(s),
                Doc::Line => match m {
                    Mode::Flat => col += 1,
                    Mode::Break => return true,
                },
                Doc::SoftLine => {
                    if m == Mode::Break {
                        return true;
                    }
                }
                Doc::HardLine | Doc::Trailing(..) => return m == Mode::Break,
                Doc::Raw(s) => match s.split_once('\n') {
                    Some((first_line, _)) => {
                        return m == Mode::Break && col + width(first_line) <= self.width;
                    }
                    None => col += width(s),
                },
                Doc::PadTo(c) => col = col.max(*c),
                Doc::Nest(_, d) | Doc::Align(d) => stack.push((m, d)),
                // Groups of the rest are not decided yet: assume they are flat
                Doc::Group(d) => stack.push((Mode::Flat, d)),
                Doc::IfBreak(b, f) => stack.push((m, if m == Mode::Flat { f } else { b })),
                Doc::Concat(ds) => {
                    for d in ds.iter().rev() {
                        stack.push((m, d));
                    }
                }
            }
        }
    }

    fn run(&mut self, doc: &Doc) {
        let mut stack: Vec<(usize, Mode, &Doc)> = vec![(0, Mode::Break, doc)];
        while let Some((i, m, d)) = stack.pop() {
            match d {
                Doc::Nil => {}
                Doc::Text(s) => self.write(s, i),
                Doc::Line => match m {
                    Mode::Flat => self.write(" ", i),
                    Mode::Break => self.newline(i),
                },
                Doc::SoftLine => {
                    if m == Mode::Break {
                        self.newline(i);
                    }
                }
                Doc::HardLine => self.newline(i),
                Doc::Raw(s) => {
                    for (k, l) in s.split('\n').enumerate() {
                        if k > 0 {
                            self.newline(0);
                            self.pending = None;
                        }
                        self.write(l, i);
                    }
                }
                Doc::PadTo(c) => {
                    let col = self.col();
                    if col < *c {
                        if self.cur.is_empty() {
                            self.pending = Some(*c);
                        } else {
                            let pad = " ".repeat(c - col);
                            self.write(&pad, i);
                        }
                    }
                }
                Doc::Trailing(t, block) => {
                    if self.comment.is_some() {
                        self.newline(i);
                    }
                    self.comment = Some((*block, t.clone()));
                }
                Doc::Nest(n, d) => stack.push((i + n, m, d)),
                Doc::Align(d) => {
                    let c = self.col();
                    stack.push((c, m, d));
                }
                Doc::Group(d) => {
                    let mode = if m == Mode::Flat || self.fits(d, &stack) { Mode::Flat } else { Mode::Break };
                    stack.push((i, mode, d));
                }
                Doc::IfBreak(b, f) => stack.push((i, m, if m == Mode::Flat { f } else { b })),
                Doc::Concat(ds) => {
                    for d in ds.iter().rev() {
                        stack.push((i, m, d));
                    }
                }
            }
        }
        if !self.cur.is_empty() || self.comment.is_some() {
            self.newline(0);
        }
    }
}

/// Lay out `doc` in `width` columns. Trailing comments start two spaces after their code; those
/// of one block whose code ends by column `cap` are aligned one column, two spaces after the
/// longest such code. Lines end with a newline and carry no trailing spaces.
pub fn render(doc: &Doc, line_width: usize, cap: usize) -> String {
    let mut r = Renderer { width: line_width, lines: Vec::new(), cur: String::new(), cur_width: 0, pending: None, comment: None };
    r.run(doc);
    let mut column: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
    for l in &r.lines {
        if let Some((b, _)) = &l.comment {
            let w = width(&l.code) + 2;
            if w <= cap {
                let c = column.entry(*b).or_insert(0);
                *c = (*c).max(w);
            }
        }
    }
    let mut out = String::new();
    for l in &r.lines {
        out.push_str(&l.code);
        if let Some((b, t)) = &l.comment {
            if l.code.is_empty() {
                out.push_str(t);
            } else {
                let w = width(&l.code);
                let col = column.get(b).copied().unwrap_or(0).max(w + 2);
                out.push_str(&" ".repeat(col - w));
                out.push_str(t);
            }
        }
        // Block comments may end lines with spaces of their own
        while out.ends_with(' ') || out.ends_with('\t') {
            out.pop();
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(xs: &[&str]) -> Doc {
        group(concat(vec![
            text("f("),
            nest(2, concat(vec![Doc::SoftLine, join(xs.iter().map(|x| text(*x)).collect(), concat(vec![text(","), Doc::Line]))])),
            Doc::SoftLine,
            text(")"),
        ]))
    }

    #[test]
    fn group_flat_or_broken() {
        assert_eq!(render(&args(&["a", "b"]), 20, 10), "f(a, b)\n");
        assert_eq!(render(&args(&["aaaaaaaa", "bbbbbbbb", "cccccccc"]), 20, 10), "f(\n  aaaaaaaa,\n  bbbbbbbb,\n  cccccccc\n)\n");
    }

    #[test]
    fn trailing_comments_align() {
        let d = concat(vec![
            text("a"),
            Doc::Trailing("// one".into(), 1),
            Doc::HardLine,
            text("abcd"),
            Doc::Trailing("// two".into(), 1),
            Doc::HardLine,
            text("a very long line"),
            Doc::Trailing("// three".into(), 1),
        ]);
        assert_eq!(render(&d, 40, 10), "a     // one\nabcd  // two\na very long line  // three\n");
    }

    #[test]
    fn pad_and_align() {
        let d = concat(vec![text("x"), Doc::PadTo(4), text("{ "), align(concat(vec![text("a"), Doc::HardLine, text("b")])), text(" }")]);
        assert_eq!(render(&d, 40, 10), "x   { a\n      b }\n");
    }
}
