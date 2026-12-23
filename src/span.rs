//! Source locations.

/// Half-open byte-offset range `[lo, hi)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default, PartialOrd, Ord)]
pub struct Span {
    pub lo: u32,
    pub hi: u32,
}

impl Span {
    pub fn new(lo: usize, hi: usize) -> Span {
        Span { lo: lo as u32, hi: hi as u32 }
    }

    /// The span covering both spans.
    pub fn to(self, other: Span) -> Span {
        Span { lo: self.lo.min(other.lo), hi: self.hi.max(other.hi) }
    }

    /// The span `by` bytes further on.
    pub fn shift(self, by: usize) -> Span {
        Span { lo: self.lo + by as u32, hi: self.hi + by as u32 }
    }

    /// Convert a relative range `[a, b)` within this span to an absolute one.
    pub fn sub(self, a: usize, b: usize) -> Span {
        Span { lo: self.lo + a as u32, hi: self.lo + b as u32 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

impl<T> Spanned<T> {
    pub fn new(node: T, span: Span) -> Self {
        Spanned { node, span }
    }
}

/// A source file with an index of line-start offsets, and the files it imports.
pub struct SourceFile {
    pub name: String,
    pub src: String,
    line_starts: Vec<usize>,
    /// The offset of its first byte: 0 for the main file
    base: usize,
    /// The imported files, directly or not, by their offsets, which follow the main file's
    parts: Vec<SourceFile>,
}

impl SourceFile {
    pub fn new(name: impl Into<String>, src: impl Into<String>) -> SourceFile {
        let src = src.into();
        let mut line_starts = vec![0];
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        SourceFile { name: name.into(), src, line_starts, base: 0, parts: vec![] }
    }

    pub(crate) fn set_base(&mut self, base: usize) {
        self.base = base;
    }

    pub(crate) fn add_parts(&mut self, parts: Vec<SourceFile>) {
        self.parts = parts;
    }

    /// The file an offset is in: this one, or one it imports.
    pub fn at(&self, offset: u32) -> &SourceFile {
        self.parts.iter().rev().find(|p| p.base <= offset as usize).unwrap_or(self)
    }

    /// 1-based (line, column) in the file the offset is in (`at`). Columns count characters.
    pub fn line_col(&self, offset: u32) -> (usize, usize) {
        let file = self.at(offset);
        if !std::ptr::eq(file, self) {
            return file.line_col(offset);
        }
        let offset = (offset as usize - self.base).min(self.src.len());
        let line = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i - 1,
        };
        let start = self.line_starts[line];
        let col = self.src[start..offset].chars().count() + 1;
        (line + 1, col)
    }

    /// Text of the given 1-based line (without the newline).
    pub fn line_text(&self, line: usize) -> &str {
        let start = self.line_starts[line - 1];
        let end = self
            .line_starts
            .get(line)
            .map(|e| e - 1)
            .unwrap_or(self.src.len());
        self.src[start..end].trim_end_matches('\r')
    }
}
