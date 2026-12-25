//! Tables of the host's types as text: their format (`polypact fmt`), and what changes in one when the spec does
//! (`polypact types --update`). Both keep the comments.

use super::{decl, is_node, HostKind, LOC_PARTS};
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
    /// Up to `=` and, for a record, the brace after it
    head: Range<usize>,
    record: bool,
    /// Fields or constructors
    parts: Vec<Range<usize>>,
}

/// The items of a table that `host::parse` accepts
fn items(toks: &[Token]) -> Vec<Item> {
    let n = toks.len() - 1; // without the end of the file
    let mut out = vec![];
    let mut i = 0;
    while i < n {
        let start = i;
        if word(&toks[i], "extern") {
            i += 3;
            out.push(Item { all: start..i, head: start..i, record: false, parts: vec![] });
            continue;
        }
        while toks[i].tok != Tok::Eq {
            i += 1;
        }
        i += 1;
        let record = toks[i].tok == Tok::LBrace;
        if record || toks[i].tok == Tok::Bar {
            i += 1;
        }
        let head = start..if record { i } else { i - usize::from(toks[i - 1].tok == Tok::Bar) };
        let (sep, mut depth, mut parts, mut from) = (if record { Tok::Comma } else { Tok::Bar }, 0, vec![], i);
        while i < n {
            let t = &toks[i];
            let next = i > from && !word(&toks[i - 1], "as") && (word(t, "type") || word(t, "extern"));
            if depth == 0 && (t.tok == sep || !record && next || record && t.tok == Tok::RBrace) {
                if i > from {
                    parts.push(from..i);
                }
                if t.tok != sep {
                    break;
                }
                from = i + 1;
            }
            depth += i32::from(t.tok == Tok::LBrace) - i32::from(t.tok == Tok::RBrace);
            i += 1;
        }
        if record {
            i += 1;
        } else if i == n && n > from {
            parts.push(from..n);
        }
        out.push(Item { all: start..i, head, record, parts });
    }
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
            if !(after.is_none() || matches!(t.tok, Tok::Comma | Tok::LParen | Tok::RParen) || after == Some(&Tok::LParen) || t.tok == Tok::RBrace && (after == Some(&Tok::LBrace) || after == Some(&Tok::Comma))) {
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

    /// Make the parts those of `want`, in place: `have` has their names. Whether there is one that stays
    fn parts(&mut self, parts: &[Range<usize>], have: &[&str], want: &[(&str, String)], sep: &str, said: &mut dyn FnMut(bool, &str)) -> bool {
        let stays: Vec<bool> = have.iter().map(|h| want.iter().any(|(w, _)| w == h)).collect();
        let Some(last) = stays.iter().rposition(|&s| s) else { return false };
        for (k, r) in parts.iter().enumerate().filter(|&(k, _)| !stays[k]) {
            said(false, have[k]);
            // With the separator after it, or that before it if nothing follows
            self.delete(if k < last { r.start..parts[k + 1].start } else { r.start - 1..r.end });
        }
        let first = stays.iter().position(|&s| s).unwrap();
        let mut after: Option<usize> = None;
        for (name, text) in want {
            if let Some(k) = have.iter().position(|h| h == name) {
                after = Some(k);
                continue;
            }
            said(true, name);
            match after {
                Some(k) => {
                    let at = self.toks[parts[k].end - 1].span.hi as usize;
                    self.edits.push((at..at, format!("{}{}", sep, text)));
                }
                None => {
                    let at = self.toks[parts[first].start].span.lo as usize;
                    self.edits.push((at..at, format!("{}{}", text, sep)));
                }
            }
        }
        true
    }
}

/// Bring a table up to date with the types of a spec: what the spec has not is taken out, and what is missing in the
/// types of the table is added with its usual names. A type that is not in the table is added if one that is
/// contains it. None: the table has syntax errors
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
    let (mut todo, mut loc) = (vec![], false);
    let its = items(&toks);
    for (t, item) in decls.iter().zip(its.iter().filter(|i| word(&toks[i.all.start], "type"))) {
        let name = t.name.name.as_str();
        have.insert(name);
        if name == "loc" {
            if let HostKind::Record(fs) = &t.kind {
                let names: Vec<&str> = fs.iter().map(|f| f.name.as_str()).collect();
                e.parts(&item.parts, &names, &LOC_PARTS.map(|p| (p, p.to_string())), ", ", &mut |new, x| changes.push(change(new, "field", x, name)));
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
        let done = match (&t.kind, &d.kind) {
            (HostKind::Record(fs), TypeKind::Record(want)) => {
                let names: Vec<&str> = fs.iter().map(|f| f.name.as_str()).collect();
                let want: Vec<(&str, String)> = want.iter().map(|f| (f.name.as_str(), f.name.clone())).collect();
                e.parts(&item.parts, &names, &want, ", ", &mut |new, x| changes.push(change(new, "field", x, name)))
            }
            (HostKind::Variant(cs), TypeKind::Variant(want)) => {
                let names: Vec<&str> = cs.iter().map(|c| c.name.name.as_str()).collect();
                let all: Vec<(&str, String)> = want.iter().map(|c| (c.name.as_str(), super::ctor(target, c))).collect();
                let ok = e.parts(&item.parts, &names, &all, " | ", &mut |new, x| changes.push(change(new, "constructor", x, name)));
                if let (true, Some(_), false) = (ok, t.tag.as_ref().or(t.loc.as_ref()), is_node(d)) {
                    changes.push(format!("`{}` has no location any more", name));
                    let open = item.head.clone().find(|&i| toks[i].tok == Tok::LBrace).unwrap();
                    e.delete(open..item.head.end - 1);
                }
                for (c, r) in cs.iter().zip(&item.parts).filter(|(c, _)| ok && !c.positions.is_empty()) {
                    let Some(w) = want.iter().find(|w| w.name == c.name.name) else { continue };
                    let n = w.payload.tys().len();
                    let named = matches!(w.payload, Payload::Record(_));
                    if named || n != c.positions.len() {
                        changes.push(format!("the fields of `{}` are others", c.name.name));
                        let open = r.clone().find(|&i| toks[i].tok == Tok::LParen).unwrap();
                        let close = r.clone().find(|&i| toks[i].tok == Tok::RParen).unwrap();
                        e.delete(open..close + 1);
                        let at = toks[close].span.hi as usize;
                        e.edits.push((at..at, super::ctor(target, w)[w.name.len()..].to_string()));
                    }
                }
                for (c, r) in cs.iter().zip(&item.parts).filter(|(c, _)| ok && !c.fields.is_empty()) {
                    let Some(w) = want.iter().find(|w| w.name == c.name.name) else { continue };
                    let open = r.clone().find(|&i| toks[i].tok == Tok::LBrace).unwrap();
                    let close = r.clone().rfind(|&i| toks[i].tok == Tok::RBrace).unwrap();
                    let names: Vec<&str> = c.fields.iter().map(|f| f.name.as_str()).collect();
                    let fields: Vec<(&str, String)> = match &w.payload {
                        Payload::Record(fs) => fs.iter().map(|f| (f.name.as_str(), f.name.clone())).collect(),
                        _ => vec![],
                    };
                    // `a, b as c`, split at the commas
                    let mut parts = vec![];
                    let mut from = open + 1;
                    for (i, t) in toks.iter().enumerate().take(close + 1).skip(open + 1) {
                        if matches!(t.tok, Tok::Comma | Tok::RBrace) {
                            if i > from {
                                parts.push(from..i);
                            }
                            from = i + 1;
                        }
                    }
                    if !e.parts(&parts, &names, &fields, ", ", &mut |new, x| changes.push(change(new, "field", x, &c.name.name))) {
                        changes.push(format!("the fields of `{}` are others", c.name.name));
                        e.delete(open..close + 1);
                        let at = toks[close].span.hi as usize;
                        e.edits.push((at..at, super::ctor(target, w)[w.name.len()..].to_string()));
                    }
                }
                ok
            }
            _ => false,
        };
        if !done {
            changes.push(format!("replaced `{}`, which is another type now", name));
            let (a, b) = (toks[item.all.start].span.lo as usize, toks[item.all.end - 1].span.hi as usize);
            // (Without the edits of its parts)
            e.edits.retain(|(r, _)| r.start < a || r.end > b);
            e.edits.push((a..b, decl(target, d).trim().to_string()));
            loc |= is_node(d);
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
        out += &format!("\n\ntype loc = {{ {} }}\n", LOC_PARTS.join(", "));
    }
    for i in add {
        let d = &types.decls[i as usize];
        changes.push(format!("added the type `{}`", d.name));
        out += &format!("\n{}", decl(target, d));
    }
    let generated = types.decls.iter().filter(|d| !d.builtin && !have.contains(d.name.as_str())).map(|d| d.name.clone()).collect();
    let table = if changes.is_empty() {
        src.to_string()
    } else {
        crate::fmt::format(&out, crate::fmt::DEFAULT_WIDTH).unwrap_or_else(|d| panic!("{:?}\n{}", d, out))
    };
    Some(Update { table, changes, generated })
}

fn change(new: bool, what: &str, x: &str, of: &str) -> String {
    if new {
        format!("added the {} `{}` to `{}`", what, x, of)
    } else {
        format!("removed the {} `{}` from `{}`", what, x, of)
    }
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
            fmt("extern ocaml   \"A\" // The tree\n// Places\ntype loc={line,column as col,end_line,}\n\n\n\ntype   Op as op_type=|Add as Plus|Sub\ntype Expr{kind as desc,loc}=\n Bin{left,right as \"r\"}as Binary|Name|Num|Const|Call|Attribute\n// The end"),
            "extern ocaml \"A\"  // The tree\n// Places\ntype loc = { line, column as col, end_line }\n\ntype Op as op_type = Add as Plus | Sub\n\
             type Expr { kind as desc, loc } =\n  | Bin { left, right as \"r\" } as Binary\n  | Name | Num | Const | Call | Attribute\n// The end\n"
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
             type Op as op_type = Div | Sub as Minus  // Of two\n\ntype Expr { kind as desc, loc } =\n  | Bin { op, x as y, left as lhs } as Binary\n  // A constant\n  | Const as K\n  | Gone { a }\n",
        );
        assert_eq!(
            u.table,
            "// Mine\nextern ocaml \"Ast\"\n\ntype loc = { line, column as col, end_line, end_column }\n\n// Gone\n\n\
             type Op as op_type = Add | Sub as Minus | Mul  // Of two\n\ntype Expr { kind as desc, loc } =\n  | Bin { op, left as lhs, right } as Binary\n  // A constant\n  | Const as K\n  | Many\n\n\
             type Lit { kind, loc } =\n  | Int | None_\n"
        );
        assert_eq!(
            u.changes,
            [
                "removed the type `Old`, which the spec does not have",
                "removed the constructor `Div` from `Op`",
                "added the constructor `Add` to `Op`",
                "added the constructor `Mul` to `Op`",
                "removed the constructor `Gone` from `Expr`",
                "added the constructor `Many` to `Expr`",
                "removed the field `x` from `Bin`",
                "added the field `right` to `Bin`",
                "added the type `Lit`"
            ]
        );
        assert_eq!(u.generated, ["Arg", "Other"]);
    }

    #[test]
    fn fields_by_position() {
        assert_eq!(fmt("extern python \"a\"\ntype E{loc}=Num ( a,b , )as N|K(x)"), "extern python \"a\"\ntype E { loc } = Num(a, b) as N | K(x)\n");
        let u = updated_for("python", "extern python \"a\"\ntype Expr = Bin(a) as B | Const(x, y) as K\ntype Lit = Int(value) | None_\n");
        assert_eq!(
            u.table,
            "extern python \"a\"\ntype Expr = Bin { op, left, right } as B | Const(_0) as K | Many(_0)\ntype Lit = Int(value) | None_\n\ntype Op = Add | Sub | Mul\n"
        );
    }

    #[test]
    fn updates_of_whole_types() {
        // Another kind of type, or nothing in common; a location that is needed now
        let u = updated("extern ocaml \"Ast\"\ntype Op = { a }\ntype Lit { kind, loc } = X | Y { a, }\ntype Arg = { value }\ntype Other { kind, loc } = B | C { x }\n");
        assert_eq!(
            u.table,
            "extern ocaml \"Ast\"\ntype Op = Add | Sub | Mul\ntype Lit { kind, loc } =\n  | Int | None_\ntype Arg = { name, value, at }\ntype Other = A | B\n\n\
             type loc = { line, column, end_line, end_column }\n\ntype Expr { kind, loc } =\n  | Bin { op, left, right }\n  | Const | Many\n"
        );
        // Fields that have no names any more, and no change
        assert!(updated("extern ocaml \"Ast\"\ntype loc = { line, column, end_line, end_column }\ntype Lit = Int { a } as I | None_\n").table.ends_with("type Lit = Int as I | None_\n"));
        let same = "extern ocaml \"Ast\"\ntype   Op=Add|Mul|Sub";
        assert_eq!(updated(same).table, same);
    }
}
