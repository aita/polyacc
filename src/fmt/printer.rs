//! From the AST (with the source and its tokens, for spellings, comments and parentheses) to a
//! [`Doc`]. The style rules are described in docs/DESIGN.md §3.10.
//!
//! Adding syntax:
//! - a declaration: a case in [`Printer::top_item`] (and [`Printer::keyword_of`], which finds
//!   where it starts);
//! - a binary operator: its spelling in [`binop_str`] (precedence is not needed: parentheses are
//!   kept as written, so the printed tokens parse as the source did);
//! - an expression: a case in [`Printer::expr_kind`].

use std::collections::HashMap;

use super::comments::{self, Comment};
use super::doc::{align, concat, group, if_break, join, nest, text, width, Doc};
use crate::ast::*;
use crate::lexer::{Tok, Token};
use crate::span::Span;

/// Column of the alternatives' actions when they cannot be aligned (on a line of their own)
/// Continuation indentation of long `token`, `start` and `feature` lines
const CONT_INDENT: usize = 6;
/// Continuation indentation of a long right-hand side: under its first symbol, after `  | `
const RHS_CONT_INDENT: usize = 4;

/// A part of a right-hand side, between which its lines may break
struct Word {
    text: String,
    /// How much more it is indented if it begins a line: the alternatives of groups that it is in, but those
    /// that it starts and those without a `|`
    depth: usize,
}

impl Word {
    fn new(text: String) -> Word {
        Word { text, depth: 0 }
    }
}

fn joined(words: &[Word]) -> String {
    words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
}

/// The spelling of a binary operator.
pub fn binop_str(op: BinOp) -> &'static str {
    op.spelling()
}

/// An attribute `#[...]` as found in the tokens
struct AttrGroup {
    lo: usize,
    name: String,
    /// Token indices of `#` and `]`
    t0: usize,
    t1: usize,
}

/// A top-level item: a declaration, or a `precedence` declaration
enum TopKind<'a> {
    Decl(&'a Decl),
    Prec(&'a Option<Name>, &'a [PrecLevel], Span),
}

struct Top<'a> {
    kind: TopKind<'a>,
    /// Attributes before it (indices into `groups`)
    attrs: Vec<usize>,
    /// Start (of its first attribute, else of its keyword), of its keyword, and end
    start: usize,
    kw: usize,
    end: usize,
}

pub struct Printer<'a> {
    src: &'a str,
    toks: &'a [Token],
    comments: Vec<Comment>,
    taken: Vec<bool>,
    groups: Vec<AttrGroup>,
    group_by_start: HashMap<usize, usize>,
    group_by_end: HashMap<usize, usize>,
    /// Token index of `(` -> of its `)`
    parens: HashMap<usize, usize>,
    /// `#[missing = e]` by the attribute's start
    missing: HashMap<usize, &'a Expr>,
    line_starts: Vec<usize>,
    width: usize,
    /// Alignment columns end by this column; longer lines do not take part
    cap: usize,
    next_block: usize,
    /// How far the declarations are indented: those of a lexical context
    indent: usize,
    /// Lay out on one line, leaving the comments where they are (see [`Printer::flat`])
    flat: bool,
}

pub fn print(src: &str, toks: &[Token], spec: &Spec, width: usize) -> String {
    let mut p = Printer::new(src, toks, width);
    for d in &spec.decls {
        if let Decl::Missing(_, e, sp) = d {
            p.missing.insert(sp.lo as usize, e);
        }
    }
    let doc = p.spec(spec);
    debug_assert!(p.taken.iter().all(|t| *t), "a comment was not printed");
    super::doc::render(&doc, width, p.cap)
}

fn is_op_tok(t: &Tok) -> bool {
    matches!(t, Tok::Lt | Tok::Gt | Tok::Eq | Tok::Bang)
}

impl<'a> Printer<'a> {
    fn new(src: &'a str, toks: &'a [Token], width: usize) -> Self {
        let comments = comments::collect(src, toks);
        let taken = vec![false; comments.len()];
        let mut groups = Vec::new();
        let mut parens = HashMap::new();
        let mut open = Vec::new();
        for (i, t) in toks.iter().enumerate() {
            match t.tok {
                Tok::LParen => open.push(i),
                Tok::RParen => {
                    if let Some(o) = open.pop() {
                        parens.insert(o, i);
                    }
                }
                _ => {}
            }
        }
        let mut i = 0;
        while i + 1 < toks.len() {
            if toks[i].tok == Tok::Hash && toks[i + 1].tok == Tok::LBracket {
                let mut depth = 0;
                let mut j = i + 1;
                while j < toks.len() {
                    match toks[j].tok {
                        Tok::LBracket => depth += 1,
                        Tok::RBracket => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        Tok::Eof => break,
                        _ => {}
                    }
                    j += 1;
                }
                let name = match toks.get(i + 2).map(|t| &t.tok) {
                    Some(Tok::LIdent(s)) => s.clone(),
                    _ => String::new(),
                };
                groups.push(AttrGroup { lo: toks[i].span.lo as usize, name, t0: i, t1: j });
                i = j + 1;
            } else {
                i += 1;
            }
        }
        let group_by_start = groups.iter().enumerate().map(|(g, a)| (a.t0, g)).collect();
        let group_by_end = groups.iter().enumerate().map(|(g, a)| (a.t1, g)).collect();
        let mut line_starts = vec![0];
        for (i, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(i + 1);
            }
        }
        Printer {
            src,
            toks,
            comments,
            taken,
            groups,
            group_by_start,
            group_by_end,
            parens,
            missing: HashMap::new(),
            line_starts,
            width,
            // 3/5 of the width, without overflow
            cap: width / 5 * 3 + width % 5 * 3 / 5,
            next_block: 0,
            indent: 0,
            flat: false,
        }
    }

    // ---------- Source helpers ----------

    fn slice(&self, sp: Span) -> &'a str {
        &self.src[sp.lo as usize..sp.hi as usize]
    }

    /// Index of the first token starting at or after `pos`
    fn tok_idx(&self, pos: usize) -> usize {
        self.toks.partition_point(|t| (t.span.lo as usize) < pos)
    }

    fn line_of(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= pos)
    }

    fn has_newline(&self, lo: usize, hi: usize) -> bool {
        lo < hi && self.src[lo..hi.min(self.src.len())].contains('\n')
    }

    /// Whether a blank line comes right before `pos` (after the code or comment before it)
    fn blank_before(&self, pos: usize) -> bool {
        let b = self.src.as_bytes();
        let mut i = pos.min(b.len());
        let mut newlines = 0;
        while i > 0 && b[i - 1].is_ascii_whitespace() {
            if b[i - 1] == b'\n' {
                newlines += 1;
            }
            i -= 1;
        }
        i > 0 && newlines >= 2
    }

    /// Whether a blank line lies anywhere in `[lo, hi)`
    fn blank_in(&self, lo: usize, hi: usize) -> bool {
        if lo >= hi {
            return false;
        }
        let mut newline_seen = false;
        for &c in &self.src.as_bytes()[lo..hi] {
            match c {
                b'\n' if newline_seen => return true,
                b'\n' => newline_seen = true,
                b' ' | b'\t' | b'\r' => {}
                _ => newline_seen = false,
            }
        }
        false
    }

    fn new_block(&mut self) -> usize {
        self.next_block += 1;
        self.next_block
    }

    /// Strip the parentheses around a span: `((e))` -> `e`
    fn core(&self, sp: Span) -> Span {
        let (mut lo, mut hi) = (sp.lo as usize, sp.hi as usize);
        loop {
            let i = self.tok_idx(lo);
            if i >= self.toks.len() || self.toks[i].span.lo as usize != lo || self.toks[i].tok != Tok::LParen {
                break;
            }
            match self.parens.get(&i) {
                Some(&j) if self.toks[j].span.hi as usize == hi && j > i + 1 => {
                    lo = self.toks[i + 1].span.lo as usize;
                    hi = self.toks[j - 1].span.hi as usize;
                }
                _ => break,
            }
        }
        Span::new(lo, hi)
    }

    fn parenthesized(&self, sp: Span) -> bool {
        self.core(sp) != sp
    }

    // ---------- Comments ----------

    fn comment_doc(c: &Comment) -> Doc {
        if c.text.contains('\n') {
            Doc::Raw(c.text.clone())
        } else {
            text(c.text.clone())
        }
    }

    /// The comments before `pos` not printed yet, each on its own line (followed by a newline),
    /// with the blank lines before them; then a blank line if one comes right before `pos`.
    /// `first`: nothing was printed yet in the enclosing sequence, so no blank line goes first.
    fn leading(&mut self, pos: usize, first: &mut bool) -> Vec<Doc> {
        let mut out = Vec::new();
        for k in 0..self.comments.len() {
            if self.taken[k] || self.comments[k].lo >= pos {
                continue;
            }
            self.taken[k] = true;
            let c = &self.comments[k];
            if c.blank_before && !*first {
                out.push(Doc::HardLine);
            }
            out.push(Self::comment_doc(c));
            out.push(Doc::HardLine);
            *first = false;
        }
        if !*first && pos < self.src.len() && self.blank_before(pos) {
            out.push(Doc::HardLine);
        }
        *first = false;
        out
    }

    /// Comments before `pos`, inside an expression or a declaration: no blank lines
    fn leading_inner(&mut self, pos: usize) -> Vec<Doc> {
        if self.flat {
            return vec![];
        }
        let mut first = true;
        let out = self.leading(pos, &mut first);
        // Drop the blank lines `leading` adds
        let mut cleaned = Vec::new();
        for d in out {
            if matches!(d, Doc::HardLine) && matches!(cleaned.last(), None | Some(Doc::HardLine)) {
                continue;
            }
            cleaned.push(d);
        }
        cleaned
    }

    /// The comments before `pos` not printed yet (those before a closing bracket), each on a
    /// line of its own, after a line break
    fn closing_comments(&mut self, pos: usize) -> Doc {
        let mut lead = self.leading_inner(pos);
        if lead.is_empty() {
            return Doc::Nil;
        }
        lead.pop();
        lead.insert(0, Doc::HardLine);
        concat(lead)
    }

    fn has_comment_in(&self, lo: usize, hi: usize) -> bool {
        self.comments.iter().zip(&self.taken).any(|(c, t)| !t && c.lo >= lo && c.lo < hi)
    }

    /// The comment right after `end` on the same line (after spaces and maybe a comma)
    fn trailing(&mut self, end: usize, block: usize) -> Doc {
        if self.flat {
            return Doc::Nil;
        }
        let Some(k) = (0..self.comments.len()).find(|&k| !self.taken[k] && self.comments[k].lo >= end) else {
            return Doc::Nil;
        };
        let c = &self.comments[k];
        let between = &self.src[end..c.lo];
        let mut commas = 0;
        for ch in between.chars() {
            match ch {
                ' ' | '\t' => {}
                ',' => commas += 1,
                _ => return Doc::Nil,
            }
        }
        if commas > 1 {
            return Doc::Nil;
        }
        self.taken[k] = true;
        // A block comment over several lines too: its first line after the code, the others as
        // written
        Doc::Trailing(c.text.clone(), block)
    }

    // ---------- Attributes ----------

    /// The attributes right before token `k`
    fn attrs_before(&self, mut k: usize) -> Vec<usize> {
        let mut gs = Vec::new();
        while k > 0 {
            match self.group_by_end.get(&(k - 1)) {
                Some(&g) => {
                    gs.push(g);
                    k = self.groups[g].t0;
                }
                None => break,
            }
        }
        gs.reverse();
        gs
    }

    /// The attributes starting at token `k`
    fn attrs_from(&self, mut k: usize) -> Vec<usize> {
        let mut gs = Vec::new();
        while let Some(&g) = self.group_by_start.get(&k) {
            gs.push(g);
            k = self.groups[g].t1 + 1;
        }
        gs
    }

    /// Tokens `a..=b` with the usual spacing
    fn join_tokens(&self, a: usize, b: usize) -> String {
        let mut s = String::new();
        for k in a..=b {
            let t = &self.toks[k];
            if k > a {
                let p = &self.toks[k - 1];
                let space = !(matches!(t.tok, Tok::RParen | Tok::RBracket | Tok::Comma)
                    || matches!(p.tok, Tok::LParen | Tok::LBracket | Tok::Hash | Tok::Bang)
                    || (t.tok == Tok::LParen && matches!(p.tok, Tok::LIdent(_) | Tok::UIdent(_)))
                    || (is_op_tok(&p.tok) && is_op_tok(&t.tok) && t.tok != Tok::Bang && p.span.hi == t.span.lo));
                if space {
                    s.push(' ');
                }
            }
            s.push_str(self.slice(t.span));
        }
        s
    }

    fn attr_doc(&mut self, g: usize) -> Doc {
        let grp = &self.groups[g];
        if grp.name == "missing" {
            if let Some(e) = self.missing.get(&grp.lo).copied() {
                let d = self.expr(e);
                return concat(vec![text("#[missing = "), d, text("]")]);
            }
        }
        text(self.join_tokens(grp.t0, grp.t1))
    }

    /// An attribute on a line of its own, after the comments inside it, with its trailing comment
    fn attr_line(&mut self, g: usize, block: usize) -> Vec<Doc> {
        let close = self.toks[self.groups[g].t1].span;
        let mut v = self.leading_inner(close.lo as usize);
        v.push(self.attr_doc(g));
        v.push(self.trailing(close.hi as usize, block));
        v.push(Doc::HardLine);
        v
    }

    fn attr_text(&mut self, g: usize) -> String {
        let d = self.attr_doc(g);
        d.flat_text().unwrap_or_else(|| {
            let grp = &self.groups[g];
            self.join_tokens(grp.t0, grp.t1)
        })
    }

    // ---------- The spec ----------

    fn keyword_of(&self, d: &Decl) -> Option<usize> {
        Some(match d {
            Decl::Data(t) => self.tok_idx(t.span.lo as usize),
            Decl::Tokens(ts) => self.tok_idx(ts[0].span.lo as usize) - 1,
            Decl::Import(r) => self.tok_idx(r.span.lo as usize) - 1,
            Decl::Skip(s) => self.tok_idx(s.span.lo as usize),
            Decl::Inside(x) => self.tok_idx(x.span.lo as usize),
            Decl::Start(ns) => self.tok_idx(ns[0].span.lo as usize) - 1,
            Decl::Extern(x) => self.tok_idx(x.span.lo as usize),
            Decl::Fun(f) => self.tok_idx(f.span.lo as usize),
            Decl::Diagnostic(d) => self.tok_idx(d.span.lo as usize),
            Decl::Rule(r) => self.tok_idx(r.span.lo as usize),
            Decl::Effect(e) => self.tok_idx(e.span.lo as usize),
            Decl::Handler(h) => self.tok_idx(h.span.lo as usize),
            Decl::Locale(l) => self.tok_idx(l.span.lo as usize),
            Decl::Feature(f) => self.tok_idx(f.span.lo as usize),
            Decl::Test(t) => self.tok_idx(t.rule.span.lo as usize) - 1,
            Decl::Prec(_, _, sp) => self.tok_idx(sp.lo as usize),
            Decl::Glr(_) | Decl::Expect(..) | Decl::Repair(_) | Decl::Missing(..) => return None,
        })
    }

    fn end_of(d: &Decl) -> usize {
        (match d {
            Decl::Data(t) => t.span.hi,
            Decl::Tokens(ts) => ts.last().unwrap().span.hi,
            Decl::Import(r) => r.span.hi,
            Decl::Skip(s) => s.span.hi,
            Decl::Inside(x) => x.span.hi,
            Decl::Start(ns) => ns.last().unwrap().span.hi,
            Decl::Extern(x) => x.span.hi,
            Decl::Fun(f) => f.span.hi,
            Decl::Diagnostic(d) => d.span.hi,
            Decl::Rule(r) => r.span.hi,
            Decl::Effect(e) => e.span.hi,
            Decl::Handler(h) => h.span.hi,
            Decl::Locale(l) => l.span.hi,
            Decl::Feature(f) => f.span.hi,
            Decl::Test(t) => t.span.hi,
            Decl::Prec(_, _, sp) | Decl::Glr(sp) | Decl::Expect(_, sp) | Decl::Repair(sp) | Decl::Missing(_, _, sp) => sp.hi,
        }) as usize
    }

    fn tops(&self, decls: &'a [Decl]) -> Vec<Top<'a>> {
        let mut out: Vec<Top<'a>> = Vec::new();
        for d in decls {
            let Some(kw) = self.keyword_of(d) else { continue };
            let attrs = self.attrs_before(kw);
            let start = attrs.first().map_or(self.toks[kw].span.lo as usize, |&g| self.groups[g].lo);
            let kind = match d {
                Decl::Prec(name, levels, sp) => TopKind::Prec(name, levels, *sp),
                d => TopKind::Decl(d),
            };
            out.push(Top { kind, attrs, start, kw: self.toks[kw].span.lo as usize, end: Self::end_of(d) });
        }
        out
    }

    fn grammar_line(&mut self, spec: &'a Spec, first: &mut bool, out: &mut Vec<Doc>) {
        let gram_kw = self.tok_idx(spec.name.span.lo as usize) - 1;
        let attrs = self.attrs_before(gram_kw);
        let start = attrs.first().map_or(self.toks[gram_kw].span.lo as usize, |&g| self.groups[g].lo);
        out.extend(self.leading(start, first));
        let block = self.new_block();
        for g in attrs {
            out.extend(self.attr_line(g, block));
        }
        out.extend(self.leading_inner(self.toks[gram_kw].span.lo as usize));
        out.push(text(format!("grammar {}", spec.name.node)));
        out.push(self.trailing(spec.name.span.hi as usize, block));
        out.push(Doc::HardLine);
        out.extend(self.leading_inner(spec.name.span.hi as usize));
    }

    fn spec(&mut self, spec: &'a Spec) -> Doc {
        let mut out = Vec::new();
        let mut first = true;
        // A part of a spec has no such line
        if !spec.name.node.is_empty() {
            self.grammar_line(spec, &mut first, &mut out);
        }
        out.extend(self.declarations(&spec.decls, &mut first));
        // The comments at the end, after a blank line if one comes before them
        let mut first = false;
        out.extend(self.leading(usize::MAX, &mut first));
        concat(out)
    }

    /// The declarations of the spec or of a lexical context, each followed by a newline
    fn declarations(&mut self, decls: &'a [Decl], first: &mut bool) -> Vec<Doc> {
        let mut out = Vec::new();
        let tops = self.tops(decls);
        // Runs of `token` and `skip` declarations without blank lines between them align their `=`
        let mut eq_col: Vec<Option<usize>> = vec![None; tops.len()];
        let mut i = 0;
        while i < tops.len() {
            let mut j = i;
            while j < tops.len()
                && matches!(tops[j].kind, TopKind::Decl(Decl::Tokens(_) | Decl::Skip(..)))
                && (j == i || !self.blank_in(tops[j - 1].end, tops[j].start))
            {
                j += 1;
            }
            if j == i {
                i += 1;
                continue;
            }
            let mut col = 0;
            for t in &tops[i..j] {
                let parts = match t.kind {
                    TopKind::Decl(Decl::Tokens(ts)) => self.token_head_tail(ts),
                    TopKind::Decl(Decl::Skip(s)) => self.skip_head_tail(s),
                    _ => None,
                };
                if let Some((head, tail)) = parts {
                    // The value goes on the next line if it does not fit
                    let h = self.indent + width(&head) + 1;
                    if h <= self.cap && h + width(&tail) + 2 <= self.width {
                        col = col.max(h);
                    }
                }
            }
            for c in &mut eq_col[i..j] {
                *c = Some(col);
            }
            i = j;
        }

        let mut run_block = self.new_block();
        for (k, t) in tops.iter().enumerate() {
            let lead = self.leading(t.start, first);
            if k == 0 || self.blank_in(tops[k - 1].end, t.start) {
                run_block = self.new_block();
            }
            out.extend(lead);
            for &g in &t.attrs {
                out.extend(self.attr_line(g, run_block));
            }
            // Comments between the attributes and the keyword
            out.extend(self.leading_inner(t.kw));
            let d = self.top_item(t, run_block, eq_col[k]);
            out.push(d);
            out.push(Doc::HardLine);
            // Comments inside it that it did not print, after it: they must not end up after the
            // blank line before the next item
            out.extend(self.leading_inner(t.end));
        }
        out
    }

    /// `inside NAME =` and its declarations
    fn inside(&mut self, x: &'a InsideDecl) -> Doc {
        let eq = self.toks[self.tok_idx(x.name.span.hi as usize)].span.hi as usize;
        let mut out = self.leading_inner(eq);
        out.push(text(format!("inside {} =", x.name.node)));
        let block = self.new_block();
        out.push(self.trailing(eq, block));
        self.indent = 2;
        let mut inner = vec![Doc::HardLine];
        inner.extend(self.declarations(&x.decls, &mut true));
        // The comments below that are indented as well
        let below = |c: &Comment| c.lo >= x.span.hi as usize && c.lo > self.line_starts[self.line_of(c.lo) - 1];
        let next = self.toks[self.tok_idx(x.span.hi as usize)].span.lo as usize;
        let own = self.comments.iter().zip(&self.taken).filter(|(c, t)| !**t && c.lo >= x.span.hi as usize);
        if let Some((c, _)) = own.take_while(|(c, _)| c.lo < next && below(c)).last() {
            let end = c.lo + 1;
            let mut lead = self.leading(end, &mut false);
            // (No blank line after them)
            while lead.len() > 1 && matches!(lead[lead.len() - 2..], [Doc::HardLine, Doc::HardLine]) {
                lead.pop();
            }
            inner.extend(lead);
        }
        inner.pop();
        self.indent = 0;
        out.push(nest(2, concat(inner)));
        concat(out)
    }

    /// One top-level item (without its attributes), ending with its trailing comment
    fn top_item(&mut self, t: &Top<'a>, run_block: usize, eq_col: Option<usize>) -> Doc {
        let d = match &t.kind {
            TopKind::Prec(name, levels, sp) => return self.precedence(name, levels, *sp),
            TopKind::Decl(d) => *d,
        };
        // Declarations that print no comments of their own: the comments inside go before them
        if let Decl::Inside(x) = d {
            return self.inside(x);
        }
        if matches!(d, Decl::Import(_) | Decl::Tokens(_) | Decl::Skip(..) | Decl::Start(_) | Decl::Extern(_) | Decl::Feature(_)) {
            let lead = self.leading_inner(t.end);
            let d = self.top_item_doc(d, t, run_block, eq_col);
            return concat(vec![concat(lead), d]);
        }
        self.top_item_doc(d, t, run_block, eq_col)
    }

    fn top_item_doc(&mut self, d: &'a Decl, t: &Top<'a>, run_block: usize, eq_col: Option<usize>) -> Doc {
        let line = |p: &mut Self, d: Doc| {
            let tr = p.trailing(t.end, run_block);
            concat(vec![d, tr])
        };
        match d {
            Decl::Data(td) => self.type_decl(td, run_block),
            Decl::Import(p) => {
                let d = text(format!("import {}", self.slice(p.span)));
                line(self, d)
            }
            Decl::Tokens(ts) => {
                let d = self.tokens(ts, eq_col.unwrap_or(0));
                line(self, d)
            }
            Decl::Skip(s) => {
                let d = match self.skip_head_tail(s) {
                    Some((head, tail)) => self.defined(head, tail, eq_col.unwrap_or(0), Doc::Nil),
                    None => text(format!("skip {}", self.slice(s.re.span))),
                };
                line(self, d)
            }
            Decl::Start(ns) => {
                let words: Vec<String> = ns.iter().map(|n| n.node.clone()).collect();
                let d = self.fill("start ", &words);
                line(self, d)
            }
            Decl::Extern(x) => {
                let ps: Vec<Doc> = x.params.iter().map(|t| text(self.ty(t))).collect();
                let d = brackets(&format!("extern {}(", x.name.node), ps, &format!(") -> {}", self.ty(&x.ret)));
                line(self, d)
            }
            Decl::Feature(f) => {
                let d = if f.values.is_empty() {
                    text(format!("feature {}", f.name.node))
                } else {
                    let words: Vec<String> = f.values.iter().map(|v| format!("| {}", v.node)).collect();
                    let mut ws = vec!["=".to_string()];
                    ws.extend(words);
                    self.fill(&format!("feature {} ", f.name.node), &ws)
                };
                line(self, d)
            }
            Decl::Fun(f) => {
                let d = self.fun(f);
                line(self, d)
            }
            Decl::Test(td) => {
                let d = self.test(td);
                line(self, d)
            }
            Decl::Diagnostic(dd) => {
                // `diagnostic(CODE) Name(T, ...)`; comments inside go before it
                let mut head = "diagnostic".to_string();
                if let Some(c) = &dd.code {
                    head.push_str(&format!("({})", c.node));
                }
                let mut v = self.leading_inner(dd.ctor.name.span.lo as usize);
                let flat = format!("{} {}", head, self.ctor_flat(&dd.ctor));
                if width(&flat) <= self.width {
                    v.extend(self.leading_inner(dd.span.hi as usize));
                    v.push(text(flat));
                } else {
                    v.push(text(format!("{} ", head)));
                    v.push(self.ctor_broken(&dd.ctor));
                }
                line(self, concat(v))
            }
            Decl::Rule(r) => self.rule(r),
            Decl::Effect(e) => self.effect(e, run_block),
            Decl::Handler(h) => self.handler(h),
            Decl::Locale(l) => self.locale(l),
            Decl::Glr(_) | Decl::Expect(..) | Decl::Repair(_) | Decl::Missing(..) | Decl::Prec(..) | Decl::Inside(_) => Doc::Nil,
        }
    }

    /// `prefix` and the words, filling lines and continuing at `CONT_INDENT`
    fn fill(&self, prefix: &str, words: &[String]) -> Doc {
        let mut out = vec![text(prefix.trim_end())];
        let mut col = self.indent + width(prefix.trim_end());
        for (i, w) in words.iter().enumerate() {
            let wl = width(w);
            if i > 0 && col + 1 + wl > self.width {
                out.push(Doc::HardLine);
                out.push(text(" ".repeat(CONT_INDENT)));
                col = self.indent + CONT_INDENT;
            } else {
                out.push(text(" "));
                col += 1;
            }
            out.push(text(w.clone()));
            col += wl;
        }
        concat(out)
    }

    // ---------- Types ----------

    fn ty(&self, t: &TypeExpr) -> String {
        match &t.kind {
            TypeExprKind::Name(n) => n.clone(),
            TypeExprKind::App(h, args) => {
                format!("{}<{}>", h.node, args.iter().map(|a| self.ty(a)).collect::<Vec<_>>().join(", "))
            }
            TypeExprKind::Tuple(ts) => format!("({})", ts.iter().map(|a| self.ty(a)).collect::<Vec<_>>().join(", ")),
        }
    }

    fn fields_flat(&self, fs: &[FieldDef]) -> String {
        if fs.is_empty() {
            return "{}".into();
        }
        format!("{{ {} }}", fs.iter().map(|f| format!("{}: {}", f.name.node, self.ty(&f.ty))).collect::<Vec<_>>().join(", "))
    }

    fn ctor_flat(&self, c: &CtorDef) -> String {
        match &c.args {
            CtorArgs::None => c.name.node.clone(),
            CtorArgs::Tuple(ts) => format!("{}({})", c.name.node, ts.iter().map(|t| self.ty(t)).collect::<Vec<_>>().join(", ")),
            CtorArgs::Record(fs) => format!("{} {}", c.name.node, self.fields_flat(fs)),
        }
    }

    /// Record fields one per line, with their comments, a comma after each
    fn fields_broken(&mut self, fs: &[FieldDef], block: usize) -> Doc {
        let mut out = Vec::new();
        let mut first = true;
        for f in fs {
            out.push(Doc::HardLine);
            let lead = self.leading(f.name.span.lo as usize, &mut first);
            out.extend(lead);
            out.push(text(format!("{}: {},", f.name.node, self.ty(&f.ty))));
            out.push(self.trailing(f.ty.span.hi as usize, block));
        }
        concat(out)
    }

    fn type_decl(&mut self, td: &TypeDef, run_block: usize) -> Doc {
        let lo = td.span.lo as usize;
        let hi = td.span.hi as usize;
        let eq = {
            let k = self.tok_idx(td.name.span.hi as usize);
            self.toks[k].span.hi as usize
        };
        let one_line = !self.has_newline(lo, hi) && !self.has_comment_in(lo, hi);
        if td.record {
            let fs = match &td.ctors[0].args {
                CtorArgs::Record(fs) => fs,
                _ => unreachable!("a record type has fields"),
            };
            let flat = format!("type {} = {}", td.name.node, self.fields_flat(fs));
            if one_line && width(&flat) <= self.width {
                let tr = self.trailing(hi, run_block);
                return concat(vec![text(flat), tr]);
            }
            let block = self.new_block();
            let brace = self.toks[self.tok_idx(eq)].span.hi as usize;
            let head_tr = self.trailing(brace, block);
            let fields = self.fields_broken(fs, block);
            let lead = self.leading_inner(hi);
            let tr = self.trailing(hi, block);
            let mut v = vec![text(format!("type {} = {{", td.name.node)), head_tr, nest(2, fields)];
            v.push(Doc::HardLine);
            if !lead.is_empty() {
                v.push(nest(2, concat(lead)));
            }
            v.push(text("}"));
            v.push(tr);
            return concat(v);
        }
        let ctors: Vec<String> = td.ctors.iter().map(|c| self.ctor_flat(c)).collect();
        let flat = format!("type {} = {}", td.name.node, ctors.join(" | "));
        if one_line && width(&flat) <= self.width {
            let tr = self.trailing(hi, run_block);
            return concat(vec![text(flat), tr]);
        }
        // One row per source line of constructors
        let block = self.new_block();
        let mut out = vec![text(format!("type {} =", td.name.node))];
        out.push(self.trailing(eq, block));
        let mut first = true;
        let mut i = 0;
        // Where the constructors end that are on the same source line, with no comments between them
        let mut j = 0;
        while i < td.ctors.len() {
            let start = {
                let k = self.tok_idx(td.ctors[i].span.lo as usize);
                if self.toks[k - 1].tok == Tok::Bar {
                    self.toks[k - 1].span.lo as usize
                } else {
                    td.ctors[i].span.lo as usize
                }
            };
            let lead = self.leading(start, &mut first);
            out.push(Doc::HardLine);
            out.extend(indent_comments(lead, 2));
            while j <= i
                || j < td.ctors.len()
                    && self.line_of(td.ctors[j].span.lo as usize) == self.line_of(td.ctors[i].span.lo as usize)
                    && !self.has_comment_in(td.ctors[i].span.lo as usize, td.ctors[j].span.lo as usize)
            {
                j += 1;
            }
            // (Each takes four columns or more, and what is longer does not fit)
            let row = format!("  | {}", ctors[i..j.min(i + self.width)].join(" | "));
            if j - i <= self.width && width(&row) <= self.width || j == i + 1 {
                if j == i + 1 && width(&row) > self.width {
                    out.push(text("  | "));
                    out.push(align(self.ctor_broken(&td.ctors[i])));
                } else {
                    out.push(text(row));
                }
                out.push(self.trailing(td.ctors[j - 1].span.hi as usize, block));
                i = j;
            } else {
                // Too long: as many constructors as fit on this line, the others on the next
                let mut n = 1;
                while width(&format!("  | {}", ctors[i..i + n + 1].join(" | "))) <= self.width {
                    n += 1;
                }
                if n == 1 && width(&format!("  | {}", ctors[i])) > self.width {
                    out.push(text("  | "));
                    out.push(align(self.ctor_broken(&td.ctors[i])));
                } else {
                    out.push(text(format!("  | {}", ctors[i..i + n].join(" | "))));
                }
                i += n;
            }
        }
        concat(out)
    }

    fn ctor_broken(&mut self, c: &CtorDef) -> Doc {
        match &c.args {
            CtorArgs::Record(fs) if !fs.is_empty() => {
                let block = self.new_block();
                let fields = self.fields_broken(fs, block);
                concat(vec![text(format!("{} {{", c.name.node)), nest(2, fields), Doc::HardLine, text("}")])
            }
            CtorArgs::Tuple(ts) => {
                let args: Vec<Doc> = ts.iter().map(|t| text(self.ty(t))).collect();
                group(concat(vec![
                    text(format!("{}(", c.name.node)),
                    nest(2, concat(vec![Doc::SoftLine, join(args, concat(vec![text(","), Doc::Line]))])),
                    Doc::SoftLine,
                    text(")"),
                ]))
            }
            _ => text(self.ctor_flat(c)),
        }
    }

    // ---------- Tokens ----------

    fn token_item(&self, t: &TokenDecl) -> String {
        let (head, tail) = self.token_parts(t);
        match tail {
            Some(tail) => format!("{} = {}", head, tail),
            None => head,
        }
    }

    /// `NAME(T)` and `"lit" | /re/`, the part after `=` without the value
    fn token_parts(&self, t: &TokenDecl) -> (String, Option<String>) {
        let mut head = String::new();
        if let Some(n) = &t.name {
            head.push_str(&n.node);
            if let Some(ty) = &t.ty {
                head.push_str(&format!("({})", self.ty(ty)));
            }
        }
        let spellings = t.pattern.iter().chain(&t.others).map(|p| self.slice(p.span)).collect::<Vec<_>>().join(" | ");
        if t.name.is_none() {
            return (spellings, None);
        }
        (head, t.pattern.as_ref().map(|_| spellings))
    }

    /// For a `token` line declaring one token with a pattern: `token NAME(T)` and the pattern
    fn token_head_tail(&self, ts: &[TokenDecl]) -> Option<(String, String)> {
        let [t] = ts else { return None };
        let (head, tail) = self.token_parts(t);
        Some((format!("token {}", head), tail?))
    }

    fn tokens(&mut self, ts: &'a [TokenDecl], eq_col: usize) -> Doc {
        if let Some((head, tail)) = self.token_head_tail(ts) {
            let value = match &ts[0].convert {
                Some(e) => {
                    let lead = self.leading_inner(self.toks[self.tok_idx(e.span.lo as usize) - 1].span.lo as usize);
                    let v = self.body(e, 4);
                    concat(vec![concat(lead), text(" ->"), v])
                }
                None => Doc::Nil,
            };
            return self.defined(head, tail, eq_col, value);
        }
        let words: Vec<String> = ts.iter().map(|t| self.token_item(t)).collect();
        self.fill("token ", &words)
    }

    /// `skip NAME` and the pattern
    fn skip_head_tail(&self, s: &SkipDecl) -> Option<(String, String)> {
        Some((format!("skip {}", s.name.as_ref()?.node), self.slice(s.re.span).to_string()))
    }

    /// `token NAME(T) = /re/ -> value`, with the `=` at `eq_col` if the head is not longer
    fn defined(&self, head: String, tail: String, eq_col: usize, value: Doc) -> Doc {
        let h = self.indent + width(&head);
        let col = if h < eq_col { eq_col } else { h + 1 };
        if col + 2 + width(&tail) <= self.width {
            return concat(vec![text(head), Doc::PadTo(col), text(format!("= {}", tail)), value]);
        }
        concat(vec![text(format!("{} =", head)), nest(2, concat(vec![Doc::HardLine, text(tail), value]))])
    }

    // ---------- Precedence ----------

    fn precedence(&mut self, name: &Option<Name>, levels: &[PrecLevel], sp: Span) -> Doc {
        let word = |l: &PrecLevel| match l.assoc {
            Assoc::Left => "left",
            Assoc::Right => "right",
            Assoc::Nonassoc => "nonassoc",
        };
        let level = |p: &Self, l: &PrecLevel, pad: usize| {
            let syms: Vec<&str> = l.syms.iter().map(|s| p.slice(s.span())).collect();
            format!("{:pad$} {}", word(l), syms.join(" "))
        };
        let (lo, end) = (sp.lo as usize, sp.hi as usize);
        let head = name.as_ref().map_or("precedence =".to_string(), |n| format!("precedence {} =", n.node));
        let flat = format!("{} {}", head, levels.iter().map(|l| level(self, l, 0)).collect::<Vec<_>>().join("  "));
        let block = self.new_block();
        if !self.has_newline(lo, end) && !self.has_comment_in(lo, end) && width(&flat) <= self.width {
            let tr = self.trailing(end, block);
            return concat(vec![text(flat), tr]);
        }
        let eq = self.toks[self.tok_idx(lo) + 1 + name.is_some() as usize].span.hi as usize;
        let mut out = vec![text(head)];
        out.push(self.trailing(eq, block));
        let pad = levels.iter().map(|l| word(l).len()).max().unwrap();
        let mut first = true;
        for l in levels {
            let lead = self.leading(l.span.lo as usize, &mut first);
            out.push(Doc::HardLine);
            out.extend(indent_comments(lead, 2));
            out.push(text(format!("  {}", level(self, l, pad))));
            out.push(self.trailing(l.span.hi as usize, block));
        }
        concat(out)
    }

    // ---------- Functions and tests ----------

    fn fun(&mut self, f: &'a FunDecl) -> Doc {
        let ps: Vec<Doc> = f.params.iter().map(|(n, t)| text(format!("{}: {}", n.node, self.ty(t)))).collect();
        // The parameters one per line if the head is too long
        let head = brackets(&format!("fn {}(", f.name.node), ps, &format!(") -> {} =", self.ty(&f.ret)));
        let eq = {
            let k = self.tok_idx(f.ret.span.hi as usize);
            self.toks[k].span.hi as usize
        };
        // Comments in the head go before it
        let lead = concat(self.leading_inner(eq));
        let block = self.new_block();
        let tr = self.trailing(eq, block);
        let broken = !matches!(tr, Doc::Nil) || self.has_newline(eq, f.body.span.lo as usize);
        let body = if broken { self.body_below(&f.body, 2) } else { self.body(&f.body, 2) };
        concat(vec![lead, head, tr, body])
    }

    fn test(&mut self, t: &'a TestDecl) -> Doc {
        let head = format!("test {} {}", t.rule.node, self.slice(t.input.span));
        // Comments in the head go before it
        let lead = concat(self.leading_inner(t.input.span.hi as usize));
        let d = match &t.expect {
            TestExpect::Value(e) => {
                let body = self.body(e, 2);
                concat(vec![text(format!("{} =", head)), body])
            }
            TestExpect::Fails(None) => text(format!("{} fails", head)),
            TestExpect::Fails(Some(m)) => {
                let lead = concat(self.leading_inner(m.span.lo as usize));
                concat(vec![lead, text(format!("{} fails {}", head, self.slice(m.span)))])
            }
        };
        concat(vec![lead, d])
    }

    // ---------- Rules ----------

    /// A symbol, as the words between which a line may break: a group's symbols and actions
    fn symbol(&mut self, s: &'a Symbol) -> Vec<Word> {
        match &s.kind {
            SymbolKind::Terminal(n) | SymbolKind::Nonterminal(n) => vec![Word::new(n.clone())],
            SymbolKind::Literal(_) => vec![Word::new(self.slice(s.span).to_string())],
            SymbolKind::Apply(n, args) => {
                // `x*`: the name's place is the suffix
                let name = self.slice(n.span);
                if let ("?" | "*" | "+", [x]) = (name, &args[..]) {
                    let mut words = self.symbol(x);
                    words.last_mut().unwrap().text.push_str(name);
                    return words;
                }
                let args: Vec<String> = args.iter().map(|a| joined(&self.symbol(a))).collect();
                vec![Word::new(format!("{}({})", n.node, args.join(", ")))]
            }
            SymbolKind::Group(alts) => {
                let mut words: Vec<Word> = Vec::new();
                for (i, a) in alts.iter().enumerate() {
                    let n = words.len();
                    for g in self.attrs_from(self.tok_idx(a.span.lo as usize)) {
                        words.push(Word::new(self.attr_text(g)));
                    }
                    for it in &a.items {
                        words.extend(self.item(it));
                    }
                    if !a.implied {
                        let action = {
                            let act = self.flat(&a.action);
                            // It would take the alternatives after it
                            let open = i + 1 < alts.len() && self.ends_in_match(&a.action);
                            if open { format!("-> ({})", act) } else { format!("-> {}", act) }
                        };
                        // On the line of the last symbol, unless they are too long for that
                        match words.last_mut() {
                            Some(w) if !a.items.is_empty() && width(&w.text) + width(&action) < self.width / 2 => w.text = format!("{} {}", w.text, action),
                            _ => words.push(Word::new(action)),
                        }
                    }
                    words[n].text.insert_str(0, if i == 0 { "(" } else { "| " });
                    // What is right below the `|` of its alternative would not belong to it
                    if i > 0 {
                        words[n + 1..].iter_mut().for_each(|w| w.depth += 1);
                    }
                    // A short alternative does not break
                    let whole = joined(&words[n..]);
                    if width(&whole) < self.width / 2 {
                        words.truncate(n);
                        words.push(Word::new(whole));
                    }
                }
                words.last_mut().unwrap().text.push(')');
                words
            }
            SymbolKind::Error => vec![Word::new("error".into())],
        }
    }

    fn item(&mut self, it: &'a Item) -> Vec<Word> {
        let mut words = self.symbol(&it.sym);
        if let Some(b) = &it.binder {
            words[0].text.insert_str(0, &format!("{}=", b.node));
        }
        if let Some(g) = &it.guard {
            let g = self.flat(g);
            words.last_mut().unwrap().text.push_str(&format!(" if {}", g));
        }
        words
    }

    /// A terminal's guard or a group's action, on one line; the comments in it go before the
    /// alternative, as others in the right-hand side
    fn flat(&mut self, e: &'a Expr) -> String {
        let outer = std::mem::replace(&mut self.flat, true);
        let d = self.expr(e);
        self.flat = outer;
        d.flat_text().expect("a flat layout has no line breaks")
    }

    // ---------- Effects and handlers ----------

    /// The rows of an effect or handler: `  | text`, each with the comments before it
    fn bar_row(&mut self, pos: usize, first: &mut bool, out: &mut Vec<Doc>) {
        let k = self.tok_idx(pos);
        let start = if self.toks[k - 1].tok == Tok::Bar { self.toks[k - 1].span.lo as usize } else { pos };
        let lead = self.leading(start, first);
        out.push(Doc::HardLine);
        out.extend(indent_comments(lead, 2));
    }

    fn effect(&mut self, e: &'a EffectDecl, run_block: usize) -> Doc {
        let (lo, hi) = (e.span.lo as usize, e.span.hi as usize);
        let ops: Vec<String> = e
            .ops
            .iter()
            .map(|o| format!("{}({}) -> {}", o.name.node, o.params.iter().map(|t| self.ty(t)).collect::<Vec<_>>().join(", "), self.ty(&o.ret)))
            .collect();
        let flat = format!("effect {} = | {}", e.name.node, ops.join(" | "));
        if !self.has_newline(lo, hi) && !self.has_comment_in(lo, hi) && width(&flat) <= self.width {
            let tr = self.trailing(hi, run_block);
            return concat(vec![text(flat), tr]);
        }
        let block = self.new_block();
        let eq = self.toks[self.tok_idx(e.name.span.hi as usize)].span.hi as usize;
        let mut out = vec![text(format!("effect {} =", e.name.node)), self.trailing(eq, block)];
        let mut first = true;
        for (o, s) in e.ops.iter().zip(ops) {
            self.bar_row(o.span.lo as usize, &mut first, &mut out);
            out.push(text(format!("  | {}", s)));
            out.push(self.trailing(o.span.hi as usize, block));
        }
        concat(out)
    }

    /// Each message on a line of its own, its translation below it if they do not fit on one
    fn locale(&mut self, l: &'a LocaleDecl) -> Doc {
        let block = self.new_block();
        let eq = self.toks[self.tok_idx(l.name.span.hi as usize)].span.hi as usize;
        // Comments in the head go before it
        let lead = concat(self.leading_inner(self.toks[self.tok_idx(eq) - 1].span.lo as usize));
        let mut out = vec![lead, text(format!("locale {} =", self.slice(l.name.span))), self.trailing(eq, block)];
        let mut first = true;
        for e in &l.entries {
            self.bar_row(e.key.span.lo as usize, &mut first, &mut out);
            let inner = self.leading_inner(e.text.span.lo as usize);
            out.extend(indent_comments(inner, 2));
            let (key, translation) = (self.slice(e.key.span), self.slice(e.text.span));
            let flat = format!("  | {} -> {}", key, translation);
            if width(&flat) <= self.width {
                out.push(text(flat));
            } else {
                out.push(text(format!("  | {} ->", key)));
                out.push(Doc::HardLine);
                out.push(text(format!("      {}", translation)));
            }
            out.push(self.trailing(e.text.span.hi as usize, block));
        }
        concat(out)
    }

    /// Each clause on a line of its own, their arrows aligned
    fn handler(&mut self, h: &'a HandlerDecl) -> Doc {
        let block = self.new_block();
        let eq = self.toks[self.tok_idx(h.effect.span.hi as usize)].span.hi as usize;
        // Comments in the head go before it
        let lead = concat(self.leading_inner(eq));
        let (name, ty, init) = &h.state;
        let e = self.expr(init);
        let state = group(concat(vec![text(format!("{}: {} =", name.node, self.ty(ty))), nest(2, concat(vec![Doc::Line, e]))]));
        let head = brackets(&format!("handler {}(", h.name.node), vec![state], &format!(") : {} =", h.effect.node));
        let mut out = vec![lead, head, self.trailing(eq, block)];
        let heads: Vec<String> =
            h.clauses.iter().map(|c| format!("  | {}({})", c.op.node, c.params.iter().map(|p| p.node.clone()).collect::<Vec<_>>().join(", "))).collect();
        let col = heads.iter().map(|s| width(s)).filter(|w| *w < self.cap).max().unwrap_or(0);
        let mut first = false;
        for (c, head) in h.clauses.iter().zip(heads) {
            self.bar_row(c.span.lo as usize, &mut first, &mut out);
            let arrow = self.toks[self.tok_idx(c.body.span.lo as usize) - 1].span;
            let inner = self.leading_inner(arrow.lo as usize);
            out.extend(indent_comments(inner, 2));
            let tr = self.trailing(arrow.hi as usize, block);
            // The arrows of clauses that go on below are not aligned
            let below = !matches!(tr, Doc::Nil) || self.breaks(&c.body);
            let b = if matches!(tr, Doc::Nil) { self.body(&c.body, 6) } else { self.body_below(&c.body, 6) };
            let flat = if below { None } else { b.flat_text() };
            let pad = col.saturating_sub(width(&head));
            let fits = flat.is_some_and(|f| width(&head) + pad + 3 + width(&f) <= self.width);
            out.push(text(format!("{}{} ->", head, " ".repeat(if fits { pad } else { 0 }))));
            out.push(tr);
            out.push(b);
            out.push(self.trailing(c.body.span.hi as usize, block));
        }
        concat(out)
    }

    /// The head of a rule (`rule name(params) =`), its trailing comment, and its alternatives
    fn rule_parts(&mut self, r: &'a RuleDecl, block: usize) -> (String, Doc, Vec<AltInfo>) {
        let mut head = format!("rule {}", r.name.node);
        if !r.params.is_empty() {
            head.push_str(&format!("({})", r.params.iter().map(|p| p.node.clone()).collect::<Vec<_>>().join(", ")));
        }
        head.push_str(" =");
        let eq_idx = {
            let mut k = self.tok_idx(r.name.span.hi as usize);
            if self.toks[k].tok == Tok::LParen {
                k = self.parens[&k] + 1;
            }
            k
        };
        let head_tr = self.trailing(self.toks[eq_idx].span.hi as usize, block);
        let mut alts: Vec<AltInfo> = Vec::new();
        let mut first = true;
        for a in &r.alts {
            let info = self.alt(a, &mut first, block);
            alts.push(info);
        }
        (head, head_tr, alts)
    }

    /// The rule on one line, if it is written so and fits
    fn rule_one_line(&self, r: &RuleDecl, head: &str, head_tr: &Doc, alts: &[AltInfo]) -> Option<String> {
        if self.has_newline(r.span.lo as usize, r.span.hi as usize)
            || !matches!(head_tr, Doc::Nil)
            || !alts.iter().all(|a| a.leading.is_empty() && a.head.is_none() && a.cell().is_some())
            || !alts[..alts.len() - 1].iter().all(|a| matches!(a.trailing, Doc::Nil) && !a.open)
        {
            return None;
        }
        let cells: Vec<String> = alts.iter().map(|a| a.cell().unwrap()).collect();
        let line = format!("{} {}", head, cells.join(" "));
        (width(&line) <= self.width).then_some(line)
    }

    /// The rows of a broken rule: each a list of alternatives, with its text when there are
    /// several (a row of one alternative is laid out with the action column)
    fn rule_rows(&self, alts: &[AltInfo]) -> Vec<(Vec<usize>, Option<String>)> {
        // Rows: alternatives written on one line stay on one line
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for (i, a) in alts.iter().enumerate() {
            let joins = i > 0 && {
                let p = &alts[i - 1];
                a.leading.is_empty()
                    && !a.blank
                    && a.head.is_none()
                    && p.head.is_none()
                    && !p.open
                    && matches!(p.trailing, Doc::Nil)
                    && a.cell().is_some()
                    && p.cell().is_some()
                    && self.line_of(a.start) == self.line_of(p.end)
            };
            if joins {
                rows.last_mut().unwrap().push(i);
            } else {
                rows.push(vec![i]);
            }
        }
        // Rows of several alternatives: split if too long for a line; then, if there are several
        // such rows, as a grid (their cells aligned) if it fits, else as written
        let row_line = |row: &[usize]| format!("  {}", row.iter().map(|&i| alts[i].cell().unwrap()).collect::<Vec<_>>().join(" "));
        let mut final_rows: Vec<(Vec<usize>, Option<String>)> = Vec::new();
        let mut k = 0;
        while k < rows.len() {
            if rows[k].len() == 1 {
                final_rows.push((rows[k].clone(), None));
                k += 1;
                continue;
            }
            // A run of rows of several alternatives: kept if they fit, else refilled
            let mut end = k;
            while end < rows.len() && rows[end].len() > 1 {
                end += 1;
            }
            if rows[k..end].iter().all(|r| width(&row_line(r)) <= self.width) {
                final_rows.extend(rows[k..end].iter().map(|r| (r.clone(), Some(row_line(r)))));
            } else {
                // A row starts after a trailing comment, and at comments or a blank line
                let mut cur: Vec<usize> = Vec::new();
                for &i in rows[k..end].iter().flatten() {
                    let a = &alts[i];
                    let breaks = cur.last().is_some_and(|&p| !matches!(alts[p].trailing, Doc::Nil)) || !a.leading.is_empty() || a.blank;
                    if !cur.is_empty() && breaks {
                        final_rows.push((std::mem::take(&mut cur), None));
                    }
                    cur.push(i);
                    if cur.len() > 1 && width(&row_line(&cur)) > self.width {
                        cur.pop();
                        final_rows.push((std::mem::replace(&mut cur, vec![i]), None));
                    }
                }
                final_rows.push((cur, None));
                for r in &mut final_rows {
                    if r.1.is_none() && r.0.len() > 1 {
                        r.1 = Some(row_line(&r.0));
                    }
                }
            }
            k = end;
        }
        // A row of one alternative is aligned with the others
        for r in &mut final_rows {
            if r.0.len() == 1 {
                r.1 = None;
            }
        }
        let multi: Vec<usize> = (0..final_rows.len()).filter(|&k| final_rows[k].1.is_some()).collect();
        if multi.len() > 1 {
            let ncol = multi.iter().map(|&k| final_rows[k].0.len()).max().unwrap();
            let mut rw = vec![0; ncol];
            let mut aw = vec![0; ncol];
            for &k in &multi {
                for (j, &i) in final_rows[k].0.iter().enumerate() {
                    rw[j] = rw[j].max(width(alts[i].rhs[0].trim_start()));
                    aw[j] = aw[j].max(width(alts[i].action_flat.as_ref().unwrap()));
                }
            }
            let mut texts = Vec::new();
            for &k in &multi {
                let row = &final_rows[k].0;
                let mut s = "  ".to_string();
                for (j, &i) in row.iter().enumerate() {
                    let a = &alts[i];
                    let act = a.action_flat.as_ref().unwrap();
                    let r = a.rhs[0].trim_start();
                    s.push_str(r);
                    s.push_str(&" ".repeat(rw[j] - width(r) + 1));
                    s.push_str(act);
                    if j + 1 < row.len() {
                        s.push_str(&" ".repeat(aw[j] - width(act) + 1));
                    }
                }
                s.truncate(s.trim_end().len());
                texts.push(s);
            }
            if texts.iter().all(|t| width(t) <= self.width) {
                for (&k, t) in multi.iter().zip(texts) {
                    final_rows[k].1 = Some(t);
                }
            }
        }
        final_rows
    }

    /// The column of a rule's `->`: one past the longest right-hand side among the alternatives on
    /// rows of their own whose action fits on the line, if one of them ends by `cap` only among
    /// those; None if there is none
    fn rule_column(&self, alts: &[AltInfo], rows: &[(Vec<usize>, Option<String>)]) -> Option<usize> {
        let singles = rows.iter().filter(|r| r.1.is_none()).map(|r| &alts[r.0[0]]).filter(|a| !a.implied && a.on_line(self.width));
        let ends: Vec<usize> = singles.map(|a| a.last_width()).collect();
        ends.iter().filter(|&&w| w < self.cap).max().or(ends.iter().max()).map(|w| w + 1)
    }

    fn rule(&mut self, r: &'a RuleDecl) -> Doc {
        let block = self.new_block();
        let (head, head_tr, mut alts) = self.rule_parts(r, block);
        if let Some(line) = self.rule_one_line(r, &head, &head_tr, &alts) {
            let tr = std::mem::replace(&mut alts.last_mut().unwrap().trailing, Doc::Nil);
            return concat(vec![text(line), tr]);
        }
        let final_rows = self.rule_rows(&alts);
        let col = self.rule_column(&alts, &final_rows).unwrap_or(0);

        let mut out = vec![text(head), head_tr];
        for (row, row_text) in final_rows {
            let i0 = row[0];
            out.push(Doc::HardLine);
            out.append(&mut alts[i0].leading);
            if let Some(t) = row_text {
                out.push(text(t));
                let last = *row.last().unwrap();
                out.push(std::mem::replace(&mut alts[last].trailing, Doc::Nil));
                continue;
            }
            let a = &mut alts[i0];
            if let Some(h) = a.head.take() {
                out.push(text(format!("  {}", h)));
                out.push(std::mem::replace(&mut a.head_trailing, Doc::Nil));
                out.push(Doc::HardLine);
            }
            for (n, l) in a.rhs.iter().enumerate() {
                if n > 0 {
                    out.push(Doc::HardLine);
                }
                out.push(text(l.clone()));
            }
            if a.implied {
                out.push(std::mem::replace(&mut a.trailing, Doc::Nil));
                continue;
            }
            // The action goes on the line of the right-hand side, at the column, or on the next
            // lines; then the arrow is not aligned
            let l = a.last_width();
            let flat = a.action_flat.as_deref().filter(|_| matches!(a.rhs_trailing, Doc::Nil));
            let fits = |c: usize| flat.is_some_and(|f| c + width(f) <= self.width);
            if fits(l + 1) {
                let c = if l < col && fits(col) { col } else { l + 1 };
                out.push(Doc::PadTo(c));
                out.push(text(flat.unwrap()));
            } else {
                out.push(text(" ->"));
                out.push(std::mem::replace(&mut a.rhs_trailing, Doc::Nil));
                out.push(std::mem::replace(&mut a.action, Doc::Nil));
            }
            out.push(std::mem::replace(&mut a.trailing, Doc::Nil));
        }
        concat(out)
    }

    fn alt(&mut self, a: &'a Alt, first: &mut bool, block: usize) -> AltInfo {
        let k = self.tok_idx(a.span.lo as usize);
        let start = if self.toks[k - 1].tok == Tok::Bar { self.toks[k - 1].span.lo as usize } else { a.span.lo as usize };
        let was_first = *first;
        let mut leading = self.leading(start, first);
        let blank = !was_first && self.blank_before(start);
        let gs = self.attrs_from(k);
        let attrs: Vec<String> = gs.iter().map(|&g| self.attr_text(g)).collect();
        let items: Vec<Word> = a.items.iter().flat_map(|it| self.item(it)).collect();
        let after_attrs = gs.last().map(|&g| self.groups[g].t1 + 1);
        // The attributes go on a line of their own after `|` if they are written so, or if the
        // line would be too long; not when there are no symbols
        let inline_width = 4 + attrs.iter().chain(items.iter().map(|w| &w.text)).map(|w| width(w) + 1).sum::<usize>();
        let own_line = !items.is_empty()
            && after_attrs.is_some_and(|t| {
                self.has_newline(self.toks[t - 1].span.hi as usize, self.toks[t].span.lo as usize) || inline_width > self.width
            });
        let mut head = None;
        let mut head_trailing = Doc::Nil;
        let mut rhs_words: Vec<Word> = Vec::new();
        let indent;
        if own_line {
            head = Some(format!("| {}", attrs.join(" ")));
            let t = after_attrs.unwrap();
            head_trailing = self.trailing(self.toks[t - 1].span.hi as usize, block);
            indent = 4;
            rhs_words.extend(items);
        } else {
            indent = 2;
            rhs_words.push(Word::new("|".into()));
            rhs_words.extend(attrs.into_iter().map(Word::new));
            rhs_words.extend(items);
        }
        // A comment after the symbols stays at the end of their line (the action goes on the
        // next); other comments inside the right-hand side go before the alternative
        let arrow = (!a.implied).then(|| self.toks[self.tok_idx(a.action.span.lo as usize) - 1].span);
        let rhs_end = match (a.items.last(), after_attrs) {
            (Some(it), _) => Some(it.span.hi as usize),
            (None, Some(t)) => Some(self.toks[t - 1].span.hi as usize),
            (None, None) => None,
        };
        let rhs_end = rhs_end.filter(|_| !a.implied);
        let mut rhs_trailing = rhs_end.map_or(Doc::Nil, |e| self.trailing(e, block));
        leading.extend(self.leading_inner(arrow.map_or(a.span.hi, |s| s.lo) as usize));
        if let (Some(arrow), Doc::Nil) = (arrow, &rhs_trailing) {
            rhs_trailing = self.trailing(arrow.hi as usize, block);
        }
        let leading = indent_comments(leading, 2);
        // Wrap a right-hand side too long for one line; the arrow stands on the last one
        let mut rhs = vec![" ".repeat(indent)];
        let last = rhs_words.len().saturating_sub(1);
        for (k, w) in rhs_words.into_iter().enumerate() {
            let arrow = if k == last && !a.implied { 3 } else { 0 };
            let cur = rhs.last_mut().unwrap();
            let fresh = cur.trim().is_empty();
            if !fresh && width(cur) + 1 + width(&w.text) + arrow > self.width {
                rhs.push(format!("{}{}", " ".repeat(RHS_CONT_INDENT + 2 * w.depth), w.text));
            } else {
                if !fresh {
                    cur.push(' ');
                }
                cur.push_str(&w.text);
            }
        }
        if a.implied {
            let trailing = self.trailing(a.span.hi as usize, block);
            return AltInfo {
                start,
                end: a.span.hi as usize,
                leading,
                blank,
                head,
                head_trailing,
                rhs,
                rhs_trailing,
                implied: true,
                action: Doc::Nil,
                action_flat: Some(String::new()),
                open: false,
                trailing,
            };
        }
        // On one line if it fits, else below, however the source has it
        let open = self.ends_in_match(&a.action);
        let kept = self.taken.iter().filter(|t| !**t).count();
        let action = self.body_below(&a.action, 6);
        // Also with comments in it, if they go elsewhere: after the alternative
        let taken = kept != self.taken.iter().filter(|t| !**t).count();
        let flat = if taken || self.breaks(&a.action) { None } else { self.body(&a.action, 6).flat_text() };
        let trailing = self.trailing(a.span.hi as usize, block);
        let action_flat = flat.map(|s| format!("->{}", s));
        AltInfo { start, end: a.span.hi as usize, leading, blank, head, head_trailing, rhs, rhs_trailing, implied: false, action, action_flat, open, trailing }
    }

    // ---------- Expressions ----------

    fn expr(&mut self, e: &'a Expr) -> Doc {
        if let ExprKind::Let(..) | ExprKind::Seq(..) = e.kind {
            return self.bracketed_steps(e);
        }
        let d = self.expr_kind(e);
        if !matches!(e.kind, ExprKind::Tuple(_) | ExprKind::Unit) && self.parenthesized(e.span) {
            concat(vec![text("("), align(d), text(")")])
        } else {
            d
        }
    }

    /// Whether `e` is an operand of a chain of `op` written without parentheses
    fn same_binop(&self, e: &Expr, op: BinOp) -> bool {
        matches!(&e.kind, ExprKind::Binary(o, ..) if *o == op) && !self.parenthesized(e.span)
    }

    fn binop_operands<'e>(&self, e: &'e Expr, op: BinOp, out: &mut Vec<&'e Expr>) {
        match &e.kind {
            ExprKind::Binary(o, l, r) if *o == op => {
                if self.same_binop(l, op) {
                    self.binop_operands(l, op, out);
                } else {
                    out.push(l);
                }
                if self.same_binop(r, op) {
                    self.binop_operands(r, op, out);
                } else {
                    out.push(r);
                }
            }
            _ => out.push(e),
        }
    }

    fn append_operands<'e>(&self, e: &'e Expr, out: &mut Vec<&'e Expr>) {
        match &e.kind {
            ExprKind::Append(l, r) => {
                for x in [l, r] {
                    if matches!(x.kind, ExprKind::Append(..)) && !self.parenthesized(x.span) {
                        self.append_operands(x, out);
                    } else {
                        out.push(x);
                    }
                }
            }
            _ => out.push(e),
        }
    }

    /// Whether `e` stands on lines of its own whatever its width: a `match` written over several
    /// lines stays so, and one with another `match` in an arm before the last would mean something
    /// else on one line
    fn breaks(&self, e: &Expr) -> bool {
        let mut found = false;
        walk(e, &mut |x| {
            if let ExprKind::Match(_, arms) = &x.kind {
                let c = self.core(x.span);
                found |= self.has_newline(c.lo as usize, c.hi as usize) || arms[..arms.len() - 1].iter().any(|a| self.ends_in_match(&a.body));
            }
        });
        found
    }

    /// The steps of a body: `let`s and the parts of a sequence
    fn steps_of(e: &'a Expr) -> Vec<&'a Expr> {
        let mut out = vec![e];
        let mut cur = e;
        while let ExprKind::Let(_, _, _, r) | ExprKind::Seq(_, r) = &cur.kind {
            out.push(r);
            cur = r;
        }
        out
    }

    /// The steps of `e`: `let x = a in b; c` where the group around them is flat, else each on a
    /// line of its own, without `in` and `;`, also if they were written so. Comes after a line break of its group.
    fn steps(&mut self, e: &'a Expr) -> Doc {
        let block = self.new_block();
        let steps = Self::steps_of(e);
        let mut out = Vec::new();
        let mut force = false;
        for (k, s) in steps.iter().enumerate() {
            // The parts are in the parentheses of the whole, if there are any
            let lead = self.leading_inner(self.core(s.span).lo as usize);
            if k > 0 {
                out.push(if lead.is_empty() && !std::mem::take(&mut force) { Doc::Line } else { Doc::HardLine });
            }
            out.extend(lead);
            let end = match &s.kind {
                ExprKind::Let(p, ty, v, _) => {
                    out.push(text("let "));
                    out.push(self.pat(p));
                    if let Some(t) = ty {
                        out.push(text(format!(": {}", self.ty(t))));
                    }
                    out.push(text(" ="));
                    out.push(self.value(v));
                    out.push(if_break(Doc::Nil, text(" in")));
                    v.span.hi
                }
                ExprKind::Seq(a, _) => {
                    // On one line, what follows would belong to its `match`
                    let open = self.ends_open(a);
                    if matches!(a.kind, ExprKind::Let(..) | ExprKind::Seq(..)) {
                        out.push(self.in_parens(a));
                    } else if open && self.flat {
                        let d = self.expr(a);
                        out.push(concat(vec![text("("), d, text(")")]));
                    } else {
                        out.push(self.top(a));
                    }
                    force = open && !self.flat;
                    out.push(if_break(Doc::Nil, text(";")));
                    a.span.hi
                }
                _ => {
                    out.push(self.top(s));
                    continue;
                }
            };
            out.push(self.trailing(end as usize, block));
            force |= !self.flat && self.has_newline(end as usize, self.core(steps[k + 1].span).lo as usize);
        }
        concat(out)
    }

    /// What stands alone: without the parentheses that a place inside of an expression needs
    fn top(&mut self, e: &'a Expr) -> Doc {
        match e.kind {
            ExprKind::Match(..) | ExprKind::If(..) | ExprKind::Assign(..) => self.expr_kind(e),
            _ => self.expr(e),
        }
    }

    /// A body after `=`, `->`, `then` or `else`: on the same line, or on the next ones
    fn body(&mut self, e: &'a Expr, n: usize) -> Doc {
        let d = self.steps(e);
        group(nest(n, concat(vec![Doc::Line, d])))
    }

    /// A body on lines of its own
    fn body_below(&mut self, e: &'a Expr, n: usize) -> Doc {
        let d = self.steps(e);
        nest(n, concat(vec![Doc::HardLine, d]))
    }

    /// The value of a `let` or `:=`, after the sign. What ends in a bracket of its own starts on
    /// the line and closes it under the name.
    fn value(&mut self, e: &'a Expr) -> Doc {
        use ExprKind::*;
        match e.kind {
            Match(..) | If(..) | Let(..) | Seq(..) => self.body(e, 2),
            CtorRecord(..) | Update(..) | List(_) | Comp(..) | Cons(..) | Call(..) | Ctor(..) | Fail(..) | Tuple(_) => {
                let d = self.expr(e);
                concat(vec![text(" "), d])
            }
            _ => {
                let d = self.expr(e);
                nest(2, concat(vec![text(" "), d]))
            }
        }
    }

    /// Several steps in parentheses
    fn in_parens(&mut self, e: &'a Expr) -> Doc {
        let d = self.steps(e);
        group(concat(vec![text("("), nest(2, concat(vec![Doc::SoftLine, d])), Doc::SoftLine, text(")")]))
    }

    /// Several steps inside of an expression: in parentheses if they are written so, or on lines
    fn bracketed_steps(&mut self, e: &'a Expr) -> Doc {
        if self.parenthesized(e.span) {
            return self.in_parens(e);
        }
        let d = self.steps(e);
        let paren = |s: &str| if_break(text(s), Doc::Nil);
        group(concat(vec![paren("("), nest(2, concat(vec![Doc::SoftLine, d])), Doc::SoftLine, paren(")")]))
    }

    /// `a op b op c`, breaking before the operators
    fn chain(&mut self, operands: Vec<&'a Expr>, op: &str) -> Doc {
        let mut rest = Vec::new();
        let first = self.operand(operands[0]);
        for (k, o) in operands.iter().enumerate().skip(1) {
            rest.push(Doc::Line);
            rest.push(text(format!("{} ", op)));
            rest.push(if k + 1 < operands.len() { self.operand(o) } else { self.expr(o) });
        }
        group(concat(vec![first, nest(2, concat(rest))]))
    }

    /// An expression before an operator or `.field`. A block at its end was ended by a line further to the left:
    /// as this may not be so here, what would take the rest gets parentheses.
    fn operand(&mut self, e: &'a Expr) -> Doc {
        let d = self.expr(e);
        if self.ends_in_body(e) && !self.parenthesized(e.span) {
            concat(vec![text("("), align(d), text(")")])
        } else {
            d
        }
    }

    /// Whether `e` ends with an `if` or `match` that is not in brackets
    fn ends_in_body(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Match(..) | ExprKind::If(..) => true,
            ExprKind::Binary(_, _, r) | ExprKind::Append(_, r) | ExprKind::Not(r) | ExprKind::Unary(_, r) => !self.parenthesized(r.span) && self.ends_in_body(r),
            _ => false,
        }
    }

    /// `open e1, e2, ... close`, one per line if they do not fit; each element with a prefix
    /// (`..` for the rest of a list, `k: ` for a keyword argument). The comments before `end`
    /// go before `close`.
    fn seq(&mut self, open: &str, es: &[(String, &'a Expr)], close: &str, end: usize) -> Doc {
        if es.is_empty() {
            let c = self.closing_comments(end);
            if matches!(c, Doc::Nil) {
                return text(format!("{}{}", open, close));
            }
            return concat(vec![text(open), nest(2, c), Doc::HardLine, text(close)]);
        }
        let mut parts = Vec::new();
        let n = es.len();
        let block = self.new_block();
        for (k, (prefix, e)) in es.iter().enumerate() {
            let lead = self.leading_inner(e.span.lo as usize);
            if k > 0 {
                parts.push(Doc::Line);
            } else {
                parts.push(Doc::SoftLine);
            }
            parts.extend(lead);
            let d = self.expr(e);
            parts.push(concat(vec![text(prefix.clone()), d]));
            if k + 1 < n {
                parts.push(text(","));
            }
            parts.push(self.trailing(e.span.hi as usize, block));
        }
        parts.push(self.closing_comments(end));
        group(concat(vec![text(open), nest(2, concat(parts)), Doc::SoftLine, text(close)]))
    }

    /// `[e | p <- xs, cond, let q = a]`; on lines, the parts after the `|` stand below each other
    fn comprehension(&mut self, e: &'a Expr, quals: &'a [Qual], end: usize) -> Doc {
        let block = self.new_block();
        let mut parts = vec![Doc::SoftLine];
        parts.extend(self.leading_inner(self.core(e.span).lo as usize));
        // (An arm would take the `|`)
        let parens = self.ends_in_match(e) && !self.parenthesized(e.span);
        let d = self.expr(e);
        parts.push(if parens { concat(vec![text("("), align(d), text(")")]) } else { d });
        parts.push(self.trailing(e.span.hi as usize, block));
        for (k, q) in quals.iter().enumerate() {
            let lo = match q {
                Qual::Gen(p, _) | Qual::Let(p, ..) => p.span.lo,
                Qual::Cond(e) => self.core(e.span).lo,
            };
            let lead = self.leading_inner(lo as usize);
            parts.push(Doc::Line);
            if k == 0 {
                parts.push(text("| "));
                parts.extend(lead);
            } else {
                parts.push(if_break(text("  "), Doc::Nil));
                parts.extend(lead);
            }
            parts.push(match q {
                Qual::Gen(p, xs) => {
                    let p = self.pat(p);
                    let xs = self.expr(xs);
                    nest(4, concat(vec![p, text(" <- "), xs]))
                }
                Qual::Cond(c) => nest(4, self.expr(c)),
                Qual::Let(p, ty, x) => {
                    let p = self.pat(p);
                    let ty = ty.as_ref().map_or(String::new(), |t| format!(": {}", self.ty(t)));
                    let x = self.expr(x);
                    nest(4, concat(vec![text("let "), p, text(ty), text(" = "), x]))
                }
            });
            if k + 1 < quals.len() {
                parts.push(text(","));
            }
            parts.push(self.trailing(q.expr().span.hi as usize, block));
        }
        parts.push(self.closing_comments(end));
        group(concat(vec![text("["), nest(2, concat(parts)), Doc::SoftLine, text("]")]))
    }

    fn plain<'e>(es: impl IntoIterator<Item = &'e Expr>) -> Vec<(String, &'e Expr)> {
        es.into_iter().map(|e| (String::new(), e)).collect()
    }

    /// `{ f: e, g }` fields (after a constructor name or `r with`); the comments before `end`
    /// go after them
    fn field_list(&mut self, fields: &'a [(Name, Expr)], end: usize) -> Doc {
        let mut parts = Vec::new();
        let block = self.new_block();
        for (k, (f, e)) in fields.iter().enumerate() {
            let lead = self.leading_inner(f.span.lo as usize);
            parts.push(Doc::Line);
            parts.extend(lead);
            if matches!(&e.kind, ExprKind::Var(v) if *v == f.node) && e.span == f.span {
                parts.push(text(f.node.clone()));
            } else {
                let d = self.expr(e);
                parts.push(concat(vec![text(format!("{}: ", f.node)), d]));
            }
            if k + 1 < fields.len() {
                parts.push(text(","));
            } else {
                parts.push(if_break(text(","), Doc::Nil));
            }
            parts.push(self.trailing(e.span.hi.max(f.span.hi) as usize, block));
        }
        parts.push(self.closing_comments(end));
        nest(2, concat(parts))
    }

    fn expr_kind(&mut self, e: &'a Expr) -> Doc {
        let core = self.core(e.span);
        match &e.kind {
            ExprKind::Var(x) => text(x.clone()),
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) => text(self.slice(core)),
            ExprKind::Bool(b) => text(if *b { "true" } else { "false" }),
            ExprKind::Unit => text("()"),
            ExprKind::Ctor(n, args) if args.is_empty() => text(n.node.clone()),
            ExprKind::Ctor(n, args) | ExprKind::Call(n, args, _) => {
                // Keyword arguments come after the positional ones
                let mut es = Self::plain(args);
                if let ExprKind::Call(_, _, kw) = &e.kind {
                    es.extend(kw.iter().map(|(k, v)| (format!("{}: ", k.node), v)));
                }
                self.seq(&format!("{}(", n.node), &es, ")", e.span.hi as usize)
            }
            ExprKind::CtorRecord(n, fields) => {
                if fields.is_empty() {
                    return text(format!("{} {{}}", n.node));
                }
                let fs = self.field_list(fields, e.span.hi as usize);
                group(concat(vec![text(format!("{} {{", n.node)), fs, Doc::Line, text("}")]))
            }
            ExprKind::Update(base, fields) => {
                let b = self.expr(base);
                let fs = self.field_list(fields, e.span.hi as usize);
                group(concat(vec![text("{ "), b, text(" with"), fs, Doc::Line, text("}")]))
            }
            ExprKind::Field(x, f) => {
                let d = self.operand(x);
                concat(vec![d, text(format!(".{}", f.node))])
            }
            ExprKind::Tuple(es) => {
                let es: Vec<&Expr> = es.iter().collect();
                if es.len() == 1 {
                    let d = self.expr(es[0]);
                    return concat(vec![text("("), d, text(",)")]);
                }
                self.seq("(", &Self::plain(es), ")", e.span.hi as usize)
            }
            ExprKind::List(es) => {
                self.seq("[", &Self::plain(es), "]", e.span.hi as usize)
            }
            ExprKind::Cons(..) => {
                // `[a, b, ..t]`: the conses of one literal share its span, which starts before
                // the elements
                let mut heads = Vec::new();
                let mut cur = e;
                while let ExprKind::Cons(h, t) = &cur.kind {
                    heads.push(&**h);
                    cur = t;
                    if !(matches!(cur.kind, ExprKind::Cons(..)) && cur.span.lo < h.span.lo) {
                        break;
                    }
                }
                let mut es = Self::plain(heads);
                es.push(("..".to_string(), cur));
                self.seq("[", &es, "]", e.span.hi as usize)
            }
            ExprKind::Comp(x, quals) => self.comprehension(x, quals, e.span.hi as usize),
            ExprKind::Append(..) => {
                let mut ops = Vec::new();
                self.append_operands(e, &mut ops);
                self.chain(ops, "++")
            }
            ExprKind::Binary(op, ..) => {
                let mut ops = Vec::new();
                self.binop_operands(e, *op, &mut ops);
                self.chain(ops, binop_str(*op))
            }
            ExprKind::Not(x) => {
                let d = self.expr(x);
                concat(vec![text("!"), d])
            }
            ExprKind::Unary(op, x) => {
                let d = self.expr(x);
                concat(vec![text(if *op == UnOp::Neg { "-" } else { "~" }), d])
            }
            ExprKind::Fail(x, None) => {
                let d = self.expr(x);
                concat(vec![text("fail("), d, text(")")])
            }
            ExprKind::Fail(x, Some(l)) => {
                let es = [(String::new(), &**x), ("loc: ".to_string(), &**l)];
                self.seq("fail(", &es, ")", e.span.hi as usize)
            }
            ExprKind::Seq(..) | ExprKind::Let(..) => self.steps(e),
            ExprKind::Assign(x, v) => {
                let (l, r) = self.unless_broken(v);
                let steps = !matches!(l, Doc::Nil);
                let v = if steps {
                    let v = self.steps(v);
                    group(nest(2, concat(vec![Doc::Line, l, v, r])))
                } else {
                    self.value(v)
                };
                concat(vec![text(format!("{} :=", x.node)), v])
            }
            ExprKind::Loc(None) => text("$loc"),
            ExprKind::Loc(Some(x)) => text(format!("$loc({})", x.node)),
            ExprKind::If(c, t, f) => {
                let c = self.expr(c);
                let t = self.steps(t);
                let tail = if matches!(f.kind, ExprKind::If(..)) && !self.has_comment_in(e.span.lo as usize, f.span.lo as usize) {
                    let f = self.top(f);
                    concat(vec![Doc::Line, text("else "), f])
                } else {
                    let (l, r) = self.unless_broken(f);
                    let f = self.steps(f);
                    concat(vec![Doc::Line, text("else"), nest(2, concat(vec![Doc::Line, l, f, r]))])
                };
                group(concat(vec![text("if "), c, text(" then"), nest(2, concat(vec![Doc::Line, t])), tail]))
            }
            ExprKind::Match(scrut, arms) => {
                // See `breaks`
                let nested = arms[..arms.len() - 1].iter().any(|a| self.ends_in_match(&a.body));
                let force = !self.flat && (nested || self.has_newline(core.lo as usize, core.hi as usize));
                let s = self.expr(scrut);
                let mut parts = vec![text("match "), s, text(" with")];
                let block = self.new_block();
                for (i, arm) in arms.iter().enumerate() {
                    let lead = self.leading_inner(arm.pat.span.lo as usize);
                    parts.push(if force || !lead.is_empty() { Doc::HardLine } else { Doc::Line });
                    parts.extend(lead);
                    parts.push(if i == 0 { if_break(text("| "), Doc::Nil) } else { text("| ") });
                    parts.push(self.pat(&arm.pat));
                    if let Some(g) = &arm.guard {
                        let g = self.expr(g);
                        parts.push(text(" if "));
                        parts.push(g);
                    }
                    parts.push(text(" ->"));
                    parts.push(if self.flat && i + 1 < arms.len() && self.ends_in_match(&arm.body) {
                        let b = self.steps(&arm.body);
                        concat(vec![text(" ("), b, text(")")])
                    } else {
                        self.body(&arm.body, 4)
                    });
                    parts.push(self.trailing(arm.body.span.hi as usize, block));
                }
                group(concat(parts))
            }
        }
    }

    /// The parentheses that several steps need on one line where a `;` would end them
    fn unless_broken(&self, e: &Expr) -> (Doc, Doc) {
        match e.kind {
            ExprKind::Let(..) | ExprKind::Seq(..) => (if_break(Doc::Nil, text("(")), if_break(Doc::Nil, text(")"))),
            _ => (Doc::Nil, Doc::Nil),
        }
    }

    /// Whether what follows `e; ` on one line would belong to the end of `e`
    fn ends_open(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Match(..) | ExprKind::Let(..) | ExprKind::Seq(..) => true,
            ExprKind::If(_, _, r) | ExprKind::Assign(_, r) => !matches!(r.kind, ExprKind::Let(..) | ExprKind::Seq(..)) && self.ends_open(r),
            ExprKind::Binary(_, _, r) | ExprKind::Append(_, r) | ExprKind::Not(r) | ExprKind::Unary(_, r) => !self.parenthesized(r.span) && self.ends_open(r),
            _ => false,
        }
    }

    /// Whether `e` ends with a `match` that is not in brackets
    fn ends_in_match(&self, e: &Expr) -> bool {
        match &e.kind {
            // Printed without its parentheses at the end of a body
            ExprKind::Match(..) => true,
            ExprKind::Let(_, _, _, r) | ExprKind::If(_, _, r) | ExprKind::Seq(_, r) | ExprKind::Assign(_, r) => self.ends_in_match(r),
            ExprKind::Binary(_, _, r) | ExprKind::Append(_, r) | ExprKind::Not(r) | ExprKind::Unary(_, r) => !self.parenthesized(r.span) && self.ends_in_match(r),
            _ => false,
        }
    }

    // ---------- Patterns ----------

    fn pat(&self, p: &Pat) -> Doc {
        let d = self.pat_kind(p);
        if !matches!(p.kind, PatKind::Tuple(_) | PatKind::Unit) && self.parenthesized(p.span) {
            concat(vec![text("("), align(d), text(")")])
        } else {
            d
        }
    }

    fn pat_kind(&self, p: &Pat) -> Doc {
        let core = self.core(p.span);
        let list = |ps: &[&Pat]| ps.iter().map(|p| self.pat(p)).collect::<Vec<_>>();
        match &p.kind {
            PatKind::Wild => text("_"),
            PatKind::Var(x) => text(x.clone()),
            PatKind::Int(_) | PatKind::Str(_) => text(self.slice(core)),
            PatKind::Bool(b) => text(b.to_string()),
            PatKind::Unit => text("()"),
            PatKind::Ctor(n, ps) if ps.is_empty() => text(n.node.clone()),
            PatKind::Ctor(n, ps) => brackets(&format!("{}(", n.node), list(&ps.iter().collect::<Vec<_>>()), ")"),
            PatKind::CtorRecord(n, fs, rest) => {
                if fs.is_empty() && *rest && self.src[n.span.hi as usize..].trim_start().starts_with('(') {
                    return text(format!("{}(..)", n.node));
                }
                let mut items: Vec<Doc> = fs
                    .iter()
                    .map(|(f, p)| {
                        if matches!(&p.kind, PatKind::Var(v) if *v == f.node) && p.span == f.span {
                            text(f.node.clone())
                        } else {
                            concat(vec![text(format!("{}: ", f.node)), self.pat(p)])
                        }
                    })
                    .collect();
                if *rest {
                    items.push(text(".."));
                }
                if items.is_empty() {
                    return text(format!("{} {{}}", n.node));
                }
                let sep = concat(vec![text(","), Doc::Line]);
                group(concat(vec![text(format!("{} {{", n.node)), nest(2, concat(vec![Doc::Line, join(items, sep)])), Doc::Line, text("}")]))
            }
            PatKind::Tuple(ps) => {
                if ps.len() == 1 {
                    concat(vec![text("("), self.pat(&ps[0]), text(",)")])
                } else {
                    brackets("(", list(&ps.iter().collect::<Vec<_>>()), ")")
                }
            }
            PatKind::List(ps) => brackets("[", list(&ps.iter().collect::<Vec<_>>()), "]"),
            PatKind::Cons(..) => {
                let mut heads = Vec::new();
                let mut cur = p;
                while let PatKind::Cons(h, t) = &cur.kind {
                    heads.push(&**h);
                    cur = t;
                    if !(matches!(cur.kind, PatKind::Cons(..)) && cur.span.lo < h.span.lo) {
                        break;
                    }
                }
                let rest = if matches!(cur.kind, PatKind::Wild) && self.slice(cur.span) == ".." { Doc::Nil } else { self.pat(cur) };
                let mut items = list(&heads);
                items.push(concat(vec![text(".."), rest]));
                brackets("[", items, "]")
            }
            PatKind::As(x, q) => concat(vec![text(format!("{} @ ", x.node)), self.pat(q)]),
            // Broken before each `|`
            PatKind::Or(ps) => group(join(ps.iter().map(|q| self.pat(q)).collect(), concat(vec![Doc::Line, text("| ")]))),
        }
    }
}

/// `open` and the items separated by commas, then `close`: on one line, or one item per line
/// indented by 2
fn brackets(open: &str, items: Vec<Doc>, close: &str) -> Doc {
    if items.is_empty() {
        return text(format!("{}{}", open, close));
    }
    let sep = concat(vec![text(","), Doc::Line]);
    group(concat(vec![text(open), nest(2, concat(vec![Doc::SoftLine, join(items, sep)])), Doc::SoftLine, text(close)]))
}

/// Calls `f` on `e` and all expressions in it
fn walk<'e>(e: &'e Expr, f: &mut impl FnMut(&'e Expr)) {
    let mut todo = vec![e];
    while let Some(e) = todo.pop() {
        f(e);
        todo.extend(crate::elab::expr::children(e));
    }
}

/// Comments (from [`Printer::leading`]) indented by `n`: the lines around them are indented by
/// their own text
fn indent_comments(docs: Vec<Doc>, n: usize) -> Vec<Doc> {
    docs.into_iter().map(|d| if matches!(d, Doc::HardLine) { d } else { concat(vec![Doc::PadTo(n), d]) }).collect()
}

/// An alternative, prepared for the rule's layout
struct AltInfo {
    /// Its `|`, and its end
    start: usize,
    end: usize,
    /// Comments before it
    leading: Vec<Doc>,
    /// A blank line comes before it
    blank: bool,
    /// `| #[when(...)]` when the attributes are on a line of their own, and that line's comment
    head: Option<String>,
    head_trailing: Doc,
    /// The right-hand side, with its indentation: `  | a=x "+" b=y` (wrapped if too long)
    rhs: Vec<String>,
    /// A comment at the end of the right-hand side's line
    rhs_trailing: Doc,
    /// There is no action
    implied: bool,
    action: Doc,
    /// `-> action` on one line, if it can be
    action_flat: Option<String>,
    /// The action ends with a `match`, which would take the alternatives after it on the line
    open: bool,
    trailing: Doc,
}

impl AltInfo {
    fn last_width(&self) -> usize {
        width(self.rhs.last().unwrap())
    }

    /// Whether the action fits on the last line of the right-hand side
    fn on_line(&self, w: usize) -> bool {
        matches!(self.rhs_trailing, Doc::Nil) && self.action_flat.as_ref().is_some_and(|f| self.last_width() + 1 + width(f) <= w)
    }

    /// `| rhs -> action` on one line, if it can be
    fn cell(&self) -> Option<String> {
        if self.head.is_some() || self.rhs.len() > 1 || !matches!(self.rhs_trailing, Doc::Nil) {
            return None;
        }
        Some(format!("{} {}", self.rhs[0].trim_start(), self.action_flat.as_ref()?).trim_end().to_string())
    }
}
