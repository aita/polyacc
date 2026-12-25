//! Tables of the host's types as text: their format (`polypact fmt`), and what changes in one when the spec does
//! (`polypact types --update`). Both keep the comments.

use super::{decl, is_node, marks, node, HostKind, Name, LOC_PARTS};
use crate::diag::Diagnostics;
use crate::elab::types::{Payload, Ty, TypeDecl, TypeId, TypeKind, TypeTable};
use crate::fmt::comments::{collect, Comment};
use crate::fmt::doc::width as columns;
use crate::lexer::{Tok, Token};
use std::collections::HashSet;
use std::ops::Range;

/// Whether the tokens are those of a table (`extern ocaml "Ast"`) and not of a spec
pub fn is_table(toks: &[Token]) -> bool {
    matches!(toks, [a, b, c, ..] if word(a, "extern") && matches!(b.tok, Tok::LIdent(_) | Tok::UIdent(_)) && matches!(c.tok, Tok::Str(_)))
}

fn word(t: &Token, w: &str) -> bool {
    matches!(&t.tok, Tok::LIdent(s) if s == w)
}

/// `extern ...` or `type ...`, as ranges of tokens
#[derive(Debug)]
struct Item {
    all: Range<usize>,
    /// Up to `=` and, for a record, the brace after it. All if there is no `=`
    head: Range<usize>,
    /// `by .. at ..`
    clauses: Range<usize>,
    eq: Option<usize>,
    record: bool,
    /// Fields or constructors
    parts: Vec<Range<usize>>,
}

/// The items of a table that `host::parse` accepts
fn items(toks: &[Token]) -> Vec<Item> {
    let marks = marks(toks);
    let mut out = vec![];
    for (k, m) in marks.iter().enumerate() {
        // (Without the end of the file)
        let all = m.start..marks.get(k + 1).map_or(toks.len() - 1, |m| m.start);
        let clauses = m.clauses.clone();
        let Some(eq) = all.clone().find(|&i| toks[i].tok == Tok::Eq) else {
            out.push(Item { head: all.clone(), all, clauses, eq: None, record: false, parts: vec![] });
            continue;
        };
        let record = toks[eq + 1].tok == Tok::LBrace;
        let from = eq + 1 + usize::from(record || toks[eq + 1].tok == Tok::Bar);
        let head = all.start..if record { from } else { eq + 1 };
        let parts = split(toks, from..all.end - usize::from(record), if record { Tok::Comma } else { Tok::Bar });
        out.push(Item { all, head, clauses, eq: Some(eq), record, parts });
    }
    out
}

/// Split a range at the tokens `sep` outside of braces, without what is empty
fn split(toks: &[Token], r: Range<usize>, sep: Tok) -> Vec<Range<usize>> {
    let (mut out, mut from, mut depth) = (vec![], r.start, 0);
    for i in r.clone() {
        if depth == 0 && toks[i].tok == sep {
            out.push(from..i);
            from = i + 1;
        }
        depth += i32::from(toks[i].tok == Tok::LBrace) - i32::from(toks[i].tok == Tok::RBrace);
    }
    out.push(from..r.end);
    out.retain(|r| !r.is_empty());
    out
}

/// Format a table without syntax errors
pub fn format(src: &str, toks: &[Token], width: usize) -> String {
    let comments = collect(src, toks);
    let mut p = Printer { src, toks, width, comments: &comments, out: String::new() };
    let mut end = 0;
    for item in items(toks) {
        let start = toks[item.all.start].span.lo as usize;
        p.leading(end, start);
        p.item(&item);
        end = toks[item.all.end - 1].span.hi as usize;
    }
    p.leading(end, src.len());
    while p.out.ends_with("\n\n") {
        p.out.pop();
    }
    p.out
}

struct Printer<'a> {
    src: &'a str,
    toks: &'a [Token],
    width: usize,
    /// Those not printed yet
    comments: &'a [Comment],
    out: String,
}

impl<'a> Printer<'a> {
    /// The comments before a place
    fn take(&mut self, before: usize) -> &'a [Comment] {
        let n = self.comments.iter().take_while(|c| c.lo < before).count();
        let (a, b) = self.comments.split_at(n);
        self.comments = b;
        a
    }

    fn blank(&mut self, from: usize, to: usize) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") && self.src[from..to].matches('\n').count() > 1 {
            self.out.push('\n');
        }
    }

    /// Between items: comments, and blank lines where there are some
    fn leading(&mut self, mut end: usize, start: usize) {
        for c in self.take(start) {
            if !c.own_line && self.out.ends_with('\n') && end > 0 {
                self.out.pop();
                self.out += "  ";
            } else {
                self.blank(end, c.lo);
            }
            self.out += &c.text;
            self.out.push('\n');
            end = c.hi;
        }
        self.blank(end, start);
    }

    /// The tokens with the usual spaces
    fn text(&self, r: Range<usize>) -> String {
        let mut out = String::new();
        for i in r.clone() {
            let t = &self.toks[i];
            let after = (i > r.start).then(|| &self.toks[i - 1].tok);
            if !(after.is_none() || matches!(t.tok, Tok::Comma | Tok::LParen | Tok::RParen | Tok::Colon) || after == Some(&Tok::LParen) || t.tok == Tok::RBrace && (after == Some(&Tok::LBrace) || after == Some(&Tok::Comma))) {
                out.push(' ');
            }
            if matches!(t.tok, Tok::RBrace | Tok::RParen) && out.ends_with(',') {
                out.pop();
                if t.tok == Tok::RBrace {
                    out.push(' ');
                }
            }
            out += &self.src[t.span.lo as usize..t.span.hi as usize];
        }
        out
    }

    fn item(&mut self, item: &Item) {
        let head = self.text(item.head.clone());
        let lo = |i: usize| self.toks[i].span.lo as usize;
        let hi = |i: usize| self.toks[i].span.hi as usize;
        if item.parts.is_empty() {
            let end = hi(item.all.end - 1);
            for c in self.take(end) {
                self.out += &format!("{}\n", c.text);
            }
            self.out += &head;
            self.out += if item.record { "}\n" } else { "\n" };
            return;
        }
        let texts: Vec<String> = item.parts.iter().map(|r| self.text(r.clone())).collect();
        // Comments in the names of the type go before it
        let head_end = hi(item.head.end - 1);
        for c in self.take(head_end) {
            self.out += &format!("{}\n", c.text);
        }
        let last = hi(item.all.end - 1);
        if self.comments.first().is_none_or(|c| c.lo > last) {
            let (sep, close) = if item.record { (", ", " }") } else { (" | ", "") };
            let one = format!("{} {}{}", head, texts.join(sep), close);
            // What is written after the `=` in a line of its own stays so
            let broken = !item.record && self.src[head_end..lo(item.parts[0].start)].contains('\n');
            if !broken && columns(&one) <= self.width {
                self.out += &format!("{}\n", one);
            } else if item.record {
                self.out += &format!("{}\n{}}}\n", head, texts.iter().map(|t| format!("  {},\n", t)).collect::<String>());
            } else {
                self.out += &format!("{}\n{}", head, fill(&texts, self.width));
            }
            return;
        }
        // With comments, each part has a line of its own
        self.out += &head;
        let first = lo(item.parts[0].start);
        self.beside(first);
        for (k, t) in texts.iter().enumerate() {
            let end = item.parts.get(k + 1).map_or(if item.record { last } else { 0 }, |r| lo(r.start));
            let part = hi(item.parts[k].end - 1);
            for c in self.take(part) {
                self.out += &format!("  {}\n", c.text);
            }
            self.out += &if item.record { format!("  {},", t) } else { format!("  | {}", t) };
            if end > 0 {
                self.beside(end);
            } else {
                self.out.push('\n');
            }
        }
        if item.record {
            self.out += "}\n";
        }
    }

    /// The comments up to `end`, which are after what is written on the line or on lines of their own
    fn beside(&mut self, end: usize) {
        for c in self.take(end) {
            if c.own_line {
                self.out += &format!("\n  {}", c.text);
            } else {
                self.out += &format!("  {}", c.text);
            }
        }
        self.out.push('\n');
    }
}

/// Constructors in lines of up to `width` columns. One with fields has a line of its own
pub(super) fn fill(ctors: &[String], width: usize) -> String {
    let mut out = String::new();
    let mut line = String::from(" ");
    for (i, c) in ctors.iter().enumerate() {
        let alone = c.contains('{') || i > 0 && ctors[i - 1].contains('{');
        if line != " " && (alone || columns(&line) + columns(c) + 3 > width) {
            out += &format!("{}\n", line);
            line = String::from(" ");
        }
        line += &format!(" | {}", c);
        while columns(&line) > width {
            // The fields of one constructor on several lines
            let Some(at) = line.match_indices(", ").map(|(i, _)| i).take_while(|&i| columns(&line[..i]) < width).last() else { break };
            out += &format!("{},\n", &line[..at]);
            line = format!("      {}", &line[at + 2..]);
        }
    }
    format!("{}{}\n", out, line)
}

/// A table that was brought up to date with a spec
#[derive(Debug)]
pub struct Update {
    pub table: String,
    /// What changed, a line each
    pub changes: Vec<String>,
    /// Types of the spec that are not in the table, which are generated
    pub generated: Vec<String>,
}

/// The language of the table's modules
pub fn target(src: &str) -> Option<String> {
    let toks = crate::lexer::lex(src, &mut Diagnostics::new());
    if !is_table(&toks) {
        return None;
    }
    match &toks[1].tok {
        Tok::LIdent(s) | Tok::UIdent(s) => Some(s.clone()),
        _ => None,
    }
}

/// Changes of the source: ranges to replace
struct Edits<'a> {
    toks: &'a [Token],
    edits: Vec<(Range<usize>, String)>,
}

impl Edits<'_> {
    fn delete(&mut self, r: Range<usize>) {
        // Token by token: comments between them stay
        for t in &self.toks[r] {
            self.edits.push((t.span.lo as usize..t.span.hi as usize, String::new()));
        }
    }

    /// Take out the parts that `want` does not have. `have` has their names. Whether something stays
    fn retain(&mut self, parts: &[Range<usize>], have: &[Name], want: &[&str], gone: &mut dyn FnMut(&str)) -> bool {
        let stays: Vec<bool> = have.iter().map(|h| want.contains(&h.name.as_str())).collect();
        let last = stays.iter().rposition(|&s| s);
        for (k, r) in parts.iter().enumerate().filter(|&(k, _)| !stays[k]) {
            gone(&have[k].name);
            if let Some(last) = last {
                // With the separator after it, or that before it if nothing follows
                self.delete(if k < last { r.start..parts[k + 1].start } else { r.start - 1..r.end });
            }
        }
        last.is_some()
    }
}

/// The first `open` in a range of tokens, up to `close`
fn between(toks: &[Token], r: Range<usize>, open: Tok, close: Tok) -> Range<usize> {
    let a = r.clone().find(|&i| toks[i].tok == open).expect("the table has it");
    let b = (a..r.end).find(|&i| toks[i].tok == close).expect("the table has it");
    a..b + 1
}

/// Bring a table up to date with the types of a spec: what the spec has not is taken out. New names are the same in the
/// host until the table says otherwise, so only constructors with fields that need names are added, and types that one
/// in the table contains. None: the table has syntax errors
pub fn update(src: &str, target: &str, types: &TypeTable, diags: &mut Diagnostics) -> Option<Update> {
    let decls = super::parse(src, target, diags)?;
    let toks = crate::lexer::lex(src, &mut Diagnostics::new());
    let mut e = Edits { toks: &toks, edits: vec![] };
    let mut changes = vec![];
    let mut have: HashSet<&str> = HashSet::new();
    let of = |d: &TypeDecl| -> Vec<Ty> {
        match &d.kind {
            TypeKind::Variant(cs) => cs.iter().flat_map(|c| c.payload.tys()).collect(),
            TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
            TypeKind::Pending => vec![],
        }
    };
    let end = |i: usize| toks[i - 1].span.hi as usize;
    let (mut todo, mut loc) = (vec![], false);
    let its = items(&toks);
    for (t, item) in decls.iter().zip(its.iter().filter(|i| word(&toks[i.all.start], "type"))) {
        let name = t.name.name.as_str();
        have.insert(name);
        if name == "loc" {
            if let HostKind::Record(fs) = &t.kind {
                if !e.retain(&item.parts, fs, &LOC_PARTS, &mut |x| changes.push(removed("field", x, name))) {
                    e.delete(item.eq.unwrap()..item.all.end);
                }
            }
            continue;
        }
        let Some(d) = types.by_name.get(name).map(|&TypeId(i)| &types.decls[i as usize]).filter(|d| !d.builtin) else {
            changes.push(format!("removed the type `{}`, which the spec does not have", name));
            e.delete(item.all.clone());
            continue;
        };
        todo.extend(of(d));
        loc |= t.loc.is_some() && is_node(d);
        if (t.tag.is_some() || t.loc.is_some()) && !is_node(d) {
            changes.push(format!("`{}` has no location of its own any more", name));
            e.delete(item.clauses.clone());
        } else if t.tag.is_none() && is_node(d) && matches!(target, "ts" | "c") {
            // An enumeration before, which needs none
            changes.push(format!("`{}` needs a field that tells its constructors apart", name));
            loc = true;
            e.edits.push((end(item.clauses.start)..end(item.clauses.start), node(target).into()));
        }
        let stays = match (&t.kind, &d.kind) {
            _ if item.eq.is_none() => true,
            (HostKind::Record(fs), TypeKind::Record(want)) => {
                let want: Vec<&str> = want.iter().map(|f| f.name.as_str()).collect();
                e.retain(&item.parts, fs, &want, &mut |x| changes.push(removed("field", x, name)))
            }
            (HostKind::Variant(cs), TypeKind::Variant(want)) => {
                let names: Vec<Name> = cs.iter().map(|c| c.name.clone()).collect();
                let all: Vec<&str> = want.iter().map(|c| c.name.as_str()).collect();
                let stays = e.retain(&item.parts, &names, &all, &mut |x| changes.push(removed("constructor", x, name)));
                for (c, r) in cs.iter().zip(&item.parts) {
                    let Some(w) = want.iter().find(|w| w.name == c.name.name) else { continue };
                    let n = w.payload.tys().len();
                    if !c.positions.is_empty() && (matches!(w.payload, Payload::Record(_)) || n != c.positions.len()) {
                        changes.push(format!("the fields of `{}` are others", c.name.name));
                        let old = between(&toks, r.clone(), Tok::LParen, Tok::RParen);
                        if !matches!(w.payload, Payload::Record(_)) {
                            e.edits.push((end(old.end)..end(old.end), super::positions(target, n)));
                        }
                        e.delete(old);
                    }
                    if !c.fields.is_empty() {
                        let old = between(&toks, r.clone(), Tok::LBrace, Tok::RBrace);
                        let parts = split(&toks, old.start + 1..old.end - 1, Tok::Comma);
                        let fields: Vec<&str> = match &w.payload {
                            Payload::Record(fs) => fs.iter().map(|f| f.name.as_str()).collect(),
                            _ => vec![],
                        };
                        if !e.retain(&parts, &c.fields, &fields, &mut |x| changes.push(removed("field", x, &c.name.name))) {
                            if fields.is_empty() {
                                e.edits.push((end(old.end)..end(old.end), super::positions(target, n)));
                            }
                            e.delete(old);
                        }
                    }
                }
                stays
            }
            _ => {
                changes.push(format!("`{}` is another kind of type now", name));
                false
            }
        };
        if !stays {
            e.delete(item.eq.unwrap()..item.all.end);
        }
        let listed = |x: &str| matches!(&t.kind, HostKind::Variant(cs) if cs.iter().any(|c| c.name.name == x));
        let new: Vec<(&str, usize)> = super::positional(target, d).filter(|(x, _)| !listed(x)).collect();
        if !new.is_empty() {
            changes.extend(new.iter().map(|(x, _)| format!("added the constructor `{}` to `{}`", x, name)));
            let new: Vec<String> = new.iter().map(|&(x, n)| format!("{}{}", x, super::positions(target, n))).collect();
            let sep = if stays && item.eq.is_some() { " | " } else { " = " };
            e.edits.push((end(item.all.end)..end(item.all.end), format!("{}{}", sep, new.join(" | "))));
        }
    }
    // What the types of the table contain
    let mut add = vec![];
    while let Some(x) = todo.pop() {
        match x {
            Ty::Named(TypeId(i)) => {
                let d = &types.decls[i as usize];
                if have.insert(&d.name) && !d.builtin {
                    add.push(i);
                    todo.extend(of(d));
                    loc |= is_node(d);
                }
            }
            Ty::Loc => loc = true,
            Ty::List(x) | Ty::Option(x) => todo.push(*x),
            Ty::Map(k, v) => todo.extend([*k, *v]),
            Ty::Tuple(xs) => todo.extend(xs),
            _ => {}
        }
    }
    add.sort();
    let mut out = src.to_string();
    e.edits.sort_by_key(|(r, _)| (r.start, r.end));
    for (r, text) in e.edits.iter().rev() {
        out.replace_range(r.clone(), text);
    }
    if loc && !have.contains("loc") {
        changes.push("added the type `loc`".into());
        out += "\n\ntype loc\n";
    }
    for (k, i) in add.into_iter().enumerate() {
        let d = &types.decls[i as usize];
        changes.push(format!("added the type `{}`", d.name));
        out += if k == 0 && !out.ends_with("type loc\n") { "\n\n" } else { "" };
        out += &decl(target, d);
    }
    let generated = types.decls.iter().filter(|d| !d.builtin && !have.contains(d.name.as_str())).map(|d| d.name.clone()).collect();
    let table = if changes.is_empty() {
        src.to_string()
    } else {
        crate::fmt::format(&out, crate::fmt::DEFAULT_WIDTH).unwrap_or_else(|d| panic!("{:?}\n{}", d, out))
    };
    Some(Update { table, changes, generated })
}

fn removed(what: &str, x: &str, of: &str) -> String {
    format!("removed the {} `{}` from `{}`", what, x, of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(src: &str) -> String {
        let out = crate::fmt::format(src, 60).unwrap();
        assert_eq!(crate::fmt::format(&out, 60).unwrap(), out, "not idempotent");
        out
    }

    #[test]
    fn style() {
        assert_eq!(
            fmt("extern ocaml   \"A\" // The tree\n// Places\ntype loc={line,column as col,end_line,}\n\n\n\ntype   Op as op_type=|Add as Plus|Sub\ntype Expr by   desc at loc=\n Bin{left,right as \"r\"}as Binary|Name|Num|Const|Call|Attribute\n// The end"),
            "extern ocaml \"A\"  // The tree\n// Places\ntype loc = { line, column as col, end_line }\n\ntype Op as op_type = Add as Plus | Sub\n\
             type Expr by desc at loc =\n  | Bin { left, right as \"r\" } as Binary\n  | Name | Num | Const | Call | Attribute\n// The end\n"
        );
        // Comments in a type: a line for each part
        assert_eq!(
            fmt("extern go \"a\"\ntype A = { x, // One\n  // Two\n  y as z }  // Three\ntype type = // Four\n  type | /* Five */ extern as type // Six\n  | C\ntype E = {}\n"),
            "extern go \"a\"\ntype A = {\n  x,  // One\n  // Two\n  y as z,\n}  // Three\ntype type =  // Four\n  | type  /* Five */\n  | extern as type  // Six\n  | C\ntype E = {}\n"
        );
        assert_eq!(
            fmt("extern go \"a\"\ntype A = Constructor { with_many, fields_that, need_more, than_one_line, of_the_table } as Made\n  | B\ntype R = { with_many, fields_that, need_more, than_one_line }"),
            "extern go \"a\"\ntype A =\n  | Constructor { with_many, fields_that, need_more,\n      than_one_line, of_the_table } as Made\n  | B\ntype R = {\n  with_many,\n  fields_that,\n  need_more,\n  than_one_line,\n}\n"
        );
    }

    fn updated(table: &str) -> Update {
        updated_for("ocaml", table)
    }

    fn updated_for(target: &str, table: &str) -> Update {
        const SPEC: &str = "grammar T
type Lit = Int(string) | None_
type Op = Add | Sub | Mul
type Expr = Bin { op: Op, left: Expr, right: Expr } | Const(Lit) | Many(List<Expr>)
type Arg = { name: string, value: Option<Expr>, at: loc }
type Other = A | B
token \"x\"
start s
rule s = | \"x\" -> Arg { name: \"\", value: None, at: $loc }
";
        let c = crate::check("t.polypact", SPEC).checked.unwrap();
        let u = update(table, target, &c.types, &mut Diagnostics::new()).unwrap();
        // It is complete now
        let mut diags = Diagnostics::new();
        assert!(super::super::load(&u.table, target, &c.types, &mut diags).is_some(), "{:?}\n{}", diags, u.table);
        let again = update(&u.table, target, &c.types, &mut Diagnostics::new()).unwrap();
        assert_eq!((again.table, again.changes), (u.table.clone(), vec![]));
        u
    }

    #[test]
    fn updates() {
        let u = updated(
            "// Mine\nextern ocaml \"Ast\"\n\ntype loc = { line, column as col, end_line, end_column }\n\n// Gone\ntype Old = { a }\n\n\
             type Op as op_type = Div | Sub as Minus  // Of two\n\ntype Expr by desc at loc =\n  | Bin { op, x as y, left as lhs } as Binary\n  // A constant\n  | Const as K\n  | Gone { a }\n",
        );
        assert_eq!(
            u.table,
            "// Mine\nextern ocaml \"Ast\"\n\ntype loc = { line, column as col, end_line, end_column }\n\n// Gone\n\n\
             type Op as op_type = Sub as Minus  // Of two\n\ntype Expr by desc at loc =\n  | Bin { op, left as lhs } as Binary\n  // A constant\n  | Const as K\n\n\
             type Lit by kind at loc\n"
        );
        assert_eq!(
            u.changes,
            [
                "removed the type `Old`, which the spec does not have",
                "removed the constructor `Div` from `Op`",
                "removed the constructor `Gone` from `Expr`",
                "removed the field `x` from `Bin`",
                "added the type `Lit`"
            ]
        );
        assert_eq!(u.generated, ["Arg", "Other"]);
    }

    #[test]
    fn fields_by_position() {
        assert_eq!(fmt("extern python \"a\"\ntype E at  loc=Num ( a,b , )as N|K(x)"), "extern python \"a\"\ntype E at loc = Num(a, b) as N | K(x)\n");
        let u = updated_for("python", "extern python \"a\"\ntype Expr = Bin(a) as B | Const(x, y) as K\ntype Lit = Int(value) | None_\n");
        assert_eq!(
            u.table,
            "extern python \"a\"\ntype Expr = Bin as B | Const(_0) as K | Many(_0)\ntype Lit = Int(value) | None_\n\ntype Op\n"
        );
        let u = updated_for("python", "extern python \"a\"\ntype loc type Expr at loc type Lit as L = {}type Op as type");
        assert_eq!(u.table, "extern python \"a\"\ntype loc\ntype Expr at loc = Const(_0) | Many(_0)\ntype Lit as L = Int(_0)\ntype Op as type\n");
        assert_eq!(u.changes.len(), 4);
    }

    #[test]
    fn names_of_c_cpp_and_rust() {
        for t in [
            "extern cpp \"ast.hpp\" as ast\n\ntype Lit by kind at loc = Int(num) | None_\n",
            "extern c \"ast.h\" prefix My\ntype Lit by kind in u at loc = Int(n) as INT in num | None_\n",
            "extern rust \"crate::ast\"\ntype Lit by desc: Desc at loc = Int | None_\n",
        ] {
            assert_eq!(fmt(&t.replace(": Desc", " :Desc").replace(" in u", "\n in  u").replace(" at ", " at\n")), t);
        }
    }

    #[test]
    fn words_that_are_names_too() {
        let t = "extern go \"a\"\ntype loc as type = { line as at, column as by }\ntype Lit as extern at at\ntype Op as as\ntype Expr at type = Const(type) as type\ntype Arg\n";
        assert_eq!(fmt(&t.replace('\n', " ")), t);
        let t = "extern c \"a.h\" prefix type\ntype Lit by type in extern at type\ntype Op as in = Add as by | Sub as at\n";
        assert_eq!(fmt(&t.replace('\n', " ")), t);
    }

    #[test]
    fn updates_of_clauses() {
        // `Lit` was an enumeration, and `Other` was none
        let u = updated_for("c", "extern c \"a.h\"\ntype Lit as lit = None_\ntype Other as other by kind in u at loc = A\n");
        assert_eq!(u.table, "extern c \"a.h\"\ntype Lit as lit by kind in u at loc = None_ | Int(f0)\ntype Other as other = A\n\ntype loc\n");
        assert_eq!(
            u.changes,
            ["`Lit` needs a field that tells its constructors apart", "added the constructor `Int` to `Lit`", "`Other` has no location of its own any more", "added the type `loc`"]
        );
    }

    #[test]
    fn updates_of_whole_types() {
        // Another kind of type, or nothing in common; a location that is needed now
        let u = updated("extern ocaml \"Ast\"\ntype Op = { a }\ntype Lit by kind at loc = X | Y { a, }\ntype Arg = { value }\ntype Other by kind at loc = B | C { x }\n");
        assert_eq!(
            u.table,
            "extern ocaml \"Ast\"\ntype Op\ntype Lit by kind at loc\ntype Arg = { value }\ntype Other = B\n\ntype loc\ntype Expr by kind at loc\n"
        );
        // Fields that have no names any more, and no change
        assert!(updated("extern ocaml \"Ast\"\ntype loc = { line, column, end_line, end_column }\ntype Lit = Int { a } as I | None_\n").table.ends_with("type Lit = Int as I | None_\n"));
        let same = "extern ocaml \"Ast\"\ntype   Op=Add|Mul|Sub";
        assert_eq!(updated(same).table, same);
    }
}
