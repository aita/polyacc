//! Tables that say which types of a spec the host's code has already (`polypact build --types FILE`): the generated parser
//! makes values of those, and defines the others.
//!
//! ```text
//! extern ocaml "Syntax.Ast"
//!
//! type loc = { line, column as col, end_line, end_column as end_col }
//!
//! type Expr by desc at loc = Binary { left as lhs } as BinOp
//! type Case as match_case
//! ```
//!
//! A table is for the target that `extern` names. The names are those of the spec. `as` gives the host's, where it is
//! not what the backend makes of the spec's. What has the same name can be left out: a field, a constructor, or all that is
//! after the name of the type.
//! `by desc at loc` says that a value is a record, with the constructor in the field `desc` and the location in `loc`. A
//! clause is there if the host has the field, and names it. In the braces are only names of the spec.

pub mod edit;

use crate::diag::Diagnostics;
use crate::elab::types::{Payload, Ty, TypeDecl, TypeId, TypeKind, TypeTable};
use crate::lexer::{Kw, Tok, Token};
use crate::span::Span;
use std::collections::HashSet;

/// The targets that take tables so far
pub const TARGETS: [&str; 8] = ["ocaml", "python", "ts", "java", "go", "rust", "cpp", "c"];

/// The name of the target in tables, if it takes them
pub fn target(name: &str) -> Option<&'static str> {
    let name = match name {
        "ml" => "ocaml",
        "py" => "python",
        "typescript" => "ts",
        "rs" => "rust",
        "c++" => "cpp",
        n => n,
    };
    TARGETS.into_iter().find(|t| *t == name)
}

/// The parts of a location, in this order
pub const LOC_PARTS: [&str; 4] = ["line", "column", "end_line", "end_column"];

/// A name of the spec, and the host's if it was given
#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub name: String,
    pub host: Option<String>,
    pub span: Span,
}

impl Name {
    /// The host's name: `usual` makes it from the spec's
    pub fn host(&self, usual: impl Fn(&str) -> String) -> String {
        self.host.clone().unwrap_or_else(|| usual(&self.name))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostCtor {
    pub name: Name,
    /// Empty if the braces were left out
    pub fields: Vec<Name>,
    /// The host's names for fields that have none in the spec: `Num(value)`. Empty if they were left out
    pub positions: Vec<Name>,
    /// C: the member of the union, `Bin as EXPR_BINARY in binary`
    pub member: Option<String>,
}

/// In what `load` returns, the names of the spec are complete
#[derive(Clone, Debug, PartialEq)]
pub enum HostKind {
    Record(Vec<Name>),
    Variant(Vec<HostCtor>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HostType {
    /// The module that has it
    pub module: String,
    pub name: Name,
    /// What the names of the module start with: `extern cpp "ast.hpp" as ast` (the namespace), `extern c "ast.h" prefix my`
    pub space: Option<String>,
    /// The names of the fields of a variant type that say which constructor it is (OCaml, Rust and C++, where a value is
    /// a record of the constructor and the location, TypeScript and C), and where: `by kind at loc`. Both have the host's name
    pub tag: Option<Name>,
    pub loc: Option<Name>,
    /// Rust: the enum of the constructors, `by kind: Desc`
    pub tag_type: Option<String>,
    /// C: the union of the constructors, `by kind in u`. None: it has no name
    pub union: Option<String>,
    pub kind: HostKind,
}

/// A checked table
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HostTypes {
    /// By type of the spec. None: generated
    pub types: Vec<Option<HostType>>,
    /// The type of locations, whose fields are those of `LOC_PARTS`
    pub loc: Option<HostType>,
}

struct Parser<'a> {
    target: &'a str,
    toks: Vec<Token>,
    i: usize,
    diags: &'a mut Diagnostics,
    marks: Vec<Mark>,
}

/// Where a declaration is in the tokens
struct Mark {
    start: usize,
    /// `by .. at ..`. Empty if there is none: the place for it
    clauses: std::ops::Range<usize>,
}

/// Those of a table without syntax errors
fn marks(toks: &[Token]) -> Vec<Mark> {
    let Some(Tok::LIdent(target) | Tok::UIdent(target)) = toks.get(1).map(|t| t.tok.clone()) else { return vec![] };
    let mut p = Parser { target: &target, toks: toks.to_vec(), i: 0, diags: &mut Diagnostics::new(), marks: vec![] };
    p.table();
    p.marks
}

/// The declarations of a table. None: there are errors
pub fn parse(src: &str, target: &str, diags: &mut Diagnostics) -> Option<Vec<HostType>> {
    let toks = crate::lexer::lex(src, diags);
    if diags.has_errors() {
        return None;
    }
    Parser { target, toks, i: 0, diags, marks: vec![] }.table()
}

impl Parser<'_> {
    fn tok(&self) -> &Tok {
        &self.toks[self.i].tok
    }

    fn span(&self) -> Span {
        self.toks[self.i].span
    }

    fn next(&mut self) {
        self.i = (self.i + 1).min(self.toks.len() - 1);
    }

    fn eat(&mut self, t: &Tok) -> bool {
        let is = self.tok() == t;
        if is {
            self.next();
        }
        is
    }

    fn is_word(&self, w: &str) -> bool {
        matches!(self.tok(), Tok::LIdent(s) if s == w)
    }

    fn expected<T>(&mut self, what: &str) -> Option<T> {
        let found = self.tok().describe();
        self.diags.error(self.span(), format!("expected {}, found {}", what, found));
        None
    }

    fn expect(&mut self, t: Tok) -> Option<()> {
        if self.eat(&t) { Some(()) } else { self.expected(&t.describe()) }
    }

    /// `name`, or `name as host`
    fn name(&mut self, what: &str) -> Option<Name> {
        let mut n = self.plain_name(what)?;
        self.rename(&mut n)?;
        Some(n)
    }

    fn plain_name(&mut self, what: &str) -> Option<Name> {
        let span = self.span();
        let name = match self.tok() {
            Tok::LIdent(s) | Tok::UIdent(s) => s.clone(),
            _ => return self.expected(what),
        };
        self.next();
        Some(Name { name, host: None, span })
    }

    fn rename(&mut self, n: &mut Name) -> Option<()> {
        if self.is_word("as") {
            self.next();
            n.host = Some(self.host_name()?);
        }
        Some(())
    }

    /// Any word: `in` and `_1` can be names in the host. What the backend cannot write, it refuses
    fn host_name(&mut self) -> Option<String> {
        let s = match self.tok() {
            Tok::LIdent(s) | Tok::UIdent(s) | Tok::Str(s) => s.clone(),
            Tok::Kw(k) => format!("{:?}", k).to_lowercase(),
            _ => return self.expected("the name in the host's code"),
        };
        self.next();
        Some(s)
    }

    /// C: `in binary`, a member of the union, or `in u`, the union
    fn inside(&mut self) -> Option<Option<String>> {
        if self.target != "c" || !self.eat(&Tok::Kw(Kw::In)) {
            return Some(None);
        }
        self.host_name().map(Some)
    }

    /// The name of a field of the host's, after `by` or `at`
    fn field(&mut self, what: &str) -> Option<Name> {
        self.next();
        let span = self.span();
        Some(Name { name: what.into(), host: Some(self.host_name()?), span })
    }

    /// What is around the constructors: `by desc at loc`, for Rust `by desc: Desc`, and for C `by kind in u`
    fn clauses(&mut self, t: &mut HostType) -> Option<()> {
        let (span, start) = (self.span(), self.i);
        if self.is_word("by") {
            t.tag = Some(self.field("kind")?);
            if self.target == "rust" && self.eat(&Tok::Colon) {
                t.tag_type = Some(self.host_name()?);
            }
            t.union = self.inside()?;
        }
        if self.is_word("at") {
            t.loc = Some(self.field("loc")?);
        }
        self.marks.last_mut().expect("the declaration has one").clauses = start..self.i;
        let what = match (self.target, t.tag.is_some(), t.loc.is_some()) {
            _ if self.is_word("by") => "`by` comes once, and before `at`: `type Expr by kind at loc`",
            _ if *self.tok() == Tok::LBrace => "the fields of a record are in braces after `=`",
            ("python" | "java" | "go", true, _) => "there is no `by` in this language, where each constructor has a type of its own: only `at`, with the field that has the location",
            ("ocaml", true, false) | ("ocaml", false, true) => "a record with the constructor in a field has the location in another: `by kind at loc`, with the names of these fields",
            ("rust" | "cpp" | "c" | "ts", false, true) => "`by` is missing before `at`: the field that tells the constructors apart, as in `by kind at loc`",
            _ => return Some(()),
        };
        self.diags.error(span, what);
        None
    }

    /// `{ a, b as c }`
    fn names(&mut self) -> Option<Vec<Name>> {
        self.expect(Tok::LBrace)?;
        let mut out = vec![];
        while !self.eat(&Tok::RBrace) {
            out.push(self.name("the name of a field")?);
            if !self.eat(&Tok::Comma) {
                self.expect(Tok::RBrace)?;
                break;
            }
        }
        Some(out)
    }

    /// `(a, b)`
    fn positions(&mut self) -> Option<Vec<Name>> {
        self.expect(Tok::LParen)?;
        let mut out = vec![];
        while !self.eat(&Tok::RParen) {
            let span = self.span();
            out.push(Name { name: self.host_name()?, host: None, span });
            if !self.eat(&Tok::Comma) {
                self.expect(Tok::RParen)?;
                break;
            }
        }
        Some(out)
    }

    fn table(&mut self) -> Option<Vec<HostType>> {
        let mut out = vec![];
        let (mut module, mut space) = (None, None);
        while *self.tok() != Tok::Eof {
            self.marks.push(Mark { start: self.i, clauses: 0..0 });
            if self.is_word("extern") {
                self.next();
                let lang = self.plain_name("the language of the module")?;
                if lang.name != self.target {
                    self.diags.error(lang.span, format!("the table is for `{}`, not for the target `{}`", lang.name, self.target));
                    return None;
                }
                let Tok::Str(s) = self.tok().clone() else { return self.expected("the module that has the types, as a string") };
                self.next();
                (module, space) = (Some(s), None);
                // (In C, not the names themselves: `EXPR_BIN` is `MY_EXPR_BIN`)
                if self.target == "cpp" && self.is_word("as") || self.target == "c" && self.is_word("prefix") {
                    self.next();
                    space = Some(self.host_name()?);
                }
            } else if self.is_word("type") {
                let Some(m) = &module else {
                    self.diags.error(self.span(), format!("the module of the type is missing: a table starts with `extern {} \"Module\"`", self.target));
                    return None;
                };
                let m = m.clone();
                self.next();
                let t = self.decl(m)?;
                out.push(HostType { space: space.clone(), ..t });
            } else {
                return self.expected("`extern` or `type`");
            }
        }
        Some(out)
    }

    fn decl(&mut self, module: String) -> Option<HostType> {
        let name = self.name("the name of a type")?;
        let mut t = HostType { module, space: None, name, tag: None, loc: None, tag_type: None, union: None, kind: HostKind::Variant(vec![]) };
        self.clauses(&mut t)?;
        if !self.eat(&Tok::Eq) {
            // All names are the same. (`load` makes a record of it if it is one)
            return Some(t);
        }
        if *self.tok() == Tok::LBrace {
            t.kind = HostKind::Record(self.names()?);
            return no_clauses(&t, self.diags).then_some(t);
        }
        self.eat(&Tok::Bar);
        let mut ctors = vec![];
        loop {
            let mut name = self.plain_name("the name of a constructor")?;
            let fields = if *self.tok() == Tok::LBrace { self.names()? } else { vec![] };
            let positions = if *self.tok() == Tok::LParen { self.positions()? } else { vec![] };
            self.rename(&mut name)?;
            if name.host.is_some() && matches!(self.tok(), Tok::LBrace | Tok::LParen) {
                self.diags.error(self.span(), "the fields come before `as`, as in `Bin { left as lhs } as Binary`");
                return None;
            }
            let member = self.inside()?;
            ctors.push(HostCtor { name, fields, positions, member });
            if !self.eat(&Tok::Bar) {
                break;
            }
        }
        t.kind = HostKind::Variant(ctors);
        Some(t)
    }
}

/// Whether a record has no `by` or `at`, as it should
fn no_clauses(t: &HostType, diags: &mut Diagnostics) -> bool {
    let Some(n) = t.tag.as_ref().or(t.loc.as_ref()) else { return true };
    diags.error(n.span, "a record has no `by` and `at`: its fields are in braces after `=`");
    false
}

/// Whether values of the type have a location of their own, which the host may keep in a record around them
fn is_node(d: &TypeDecl) -> bool {
    matches!(d.kind, TypeKind::Variant(_)) && !d.is_enum()
}

/// Read a table for a spec with these types. None: there are errors
pub fn load(src: &str, target: &str, types: &TypeTable, diags: &mut Diagnostics) -> Option<HostTypes> {
    let decls = parse(src, target, diags)?;
    let mut out = HostTypes { types: vec![None; types.decls.len()], loc: None };
    for mut t in decls {
        if t.kind == HostKind::Variant(vec![]) && (t.name.name == "loc" || types.by_name.get(&t.name.name).is_some_and(|i| matches!(types.decls[i.0 as usize].kind, TypeKind::Record(_)))) {
            t.kind = HostKind::Record(vec![]);
            no_clauses(&t, diags);
        }
        let (name, span) = (&t.name.name.clone(), t.name.span);
        if name == "loc" {
            match &mut t.kind {
                HostKind::Record(fs) => complete(fs, &LOC_PARTS, "loc", "field", diags),
                _ => diags.error(span, format!("a location is a record: `type loc = {{ {} }}`", LOC_PARTS.join(", "))),
            }
            if out.loc.replace(t.clone()).is_some() {
                diags.error(span, "`loc` is in the table twice");
            }
            continue;
        }
        let Some(&TypeId(id)) = types.by_name.get(name) else {
            diags.error(span, format!("the spec has no type `{}`", name));
            continue;
        };
        let d = &types.decls[id as usize];
        if d.builtin {
            diags.error(span, format!("`{}` is a type of polypact, which is always generated", name));
            continue;
        }
        match (&mut t.kind, &d.kind) {
            (HostKind::Record(have), TypeKind::Record(want)) => {
                complete(have, &want.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), name, "field", diags);
            }
            (HostKind::Variant(have), TypeKind::Variant(want)) => {
                let mut names: Vec<Name> = have.iter().map(|c| c.name.clone()).collect();
                complete(&mut names, &want.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), name, "constructor", diags);
                *have = names.into_iter().map(|n| have.iter().find(|c| c.name == n).cloned().unwrap_or(HostCtor { name: n, fields: vec![], positions: vec![], member: None })).collect();
                for c in have.iter_mut().filter(|c| !c.fields.is_empty()) {
                    match want.iter().find(|w| w.name == c.name.name).map(|w| &w.payload) {
                        Some(Payload::Record(fs)) => {
                            complete(&mut c.fields, &fs.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), &c.name.name, "field", diags);
                        }
                        Some(_) => diags.error(c.name.span, format!("the fields of `{}` have no names in the spec", c.name.name)),
                        None => {}
                    }
                }
                for c in have.iter().filter(|c| !c.positions.is_empty()) {
                    match want.iter().find(|w| w.name == c.name.name).map(|w| &w.payload) {
                        Some(Payload::Record(_)) => diags.error(c.name.span, format!("the fields of `{}` have names in the spec: write `{{ .. }}`", c.name.name)),
                        Some(p) if p.tys().len() != c.positions.len() => {
                            diags.error(c.name.span, format!("`{}` has {} field(s) in the spec, not {}", c.name.name, p.tys().len(), c.positions.len()));
                        }
                        _ => {}
                    }
                }
                if matches!(target, "ts" | "c") && t.tag.is_none() && is_node(d) {
                    diags.error(span, format!("the table does not say which field of `{0}` tells its constructors apart: write `type {0} by kind`, with the name of the field", name));
                }
                if let (Some(k), false) = (t.tag.as_ref().or(t.loc.as_ref()), is_node(d)) {
                    diags.error(k.span, format!("no constructor of `{}` has fields, so its values have no location", name));
                }
            }
            (HostKind::Record(_), _) => diags.error(span, format!("`{}` is a variant type in the spec, not a record", name)),
            (HostKind::Variant(_), _) => diags.error(span, format!("`{}` is a record in the spec, not a variant type", name)),
        }
        if out.types[id as usize].replace(t.clone()).is_some() {
            diags.error(span, format!("`{}` is in the table twice", name));
        }
    }
    if diags.has_errors() {
        return None;
    }
    // What the host's types contain, it has too: it cannot refer to the generated module
    for (t, d) in out.types.iter().zip(&types.decls) {
        let Some(t) = t else { continue };
        let mut todo: Vec<Ty> = match &d.kind {
            TypeKind::Variant(cs) => cs.iter().flat_map(|c| c.payload.tys()).collect(),
            TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
            TypeKind::Pending => vec![],
        };
        let mut seen = HashSet::new();
        while let Some(x) = todo.pop() {
            match x {
                Ty::Named(TypeId(i)) if out.types[i as usize].is_none() && seen.insert(i) => {
                    let other = &types.decls[i as usize].name;
                    diags.error(t.name.span, format!("`{}` contains `{}`, which is not in the table", d.name, other));
                }
                Ty::Loc if out.loc.is_none() && seen.insert(u32::MAX) => {
                    diags.error(t.name.span, format!("`{}` contains a location, but `loc` is not in the table", d.name));
                }
                Ty::List(x) | Ty::Option(x) => todo.push(*x),
                Ty::Map(k, v) => todo.extend([*k, *v]),
                Ty::Tuple(xs) => todo.extend(xs),
                _ => {}
            }
        }
        if t.loc.is_some() && out.loc.is_none() {
            diags.error(t.name.span, format!("`{}` has a location, but `loc` is not in the table", d.name));
        }
    }
    (!diags.has_errors()).then_some(out)
}

/// The names are those of the spec, each once, in any order. Those that are left out are the same in the host
fn complete(have: &mut Vec<Name>, want: &[&str], of: &str, what: &str, diags: &mut Diagnostics) {
    let mut seen = HashSet::new();
    for n in have.iter() {
        if !want.contains(&n.name.as_str()) {
            diags.error(n.span, format!("`{}` has no {} `{}` in the spec", of, what, n.name));
        } else if !seen.insert(&n.name) {
            diags.error(n.span, format!("the {} `{}` is there twice", what, n.name));
        }
    }
    if want.iter().any(|w| !have.iter().any(|n| n.name == **w)) {
        let usual = |w: &str| Name { name: w.into(), host: None, span: Span::default() };
        *have = want.iter().map(|w| have.iter().find(|n| n.name == **w).cloned().unwrap_or_else(|| usual(w))).collect();
    }
}

/// The table that says that `module` has all types of a spec, with the usual names, to be edited
pub fn template(target: &str, module: &str, types: &TypeTable) -> String {
    let mut out = format!("extern {} {:?}\n\ntype loc\n", target, module);
    for d in types.decls.iter().filter(|d| !d.builtin) {
        out += &decl(target, d);
    }
    out
}

/// What the parser puts before the number of a field without a name
fn position(target: &str) -> &'static str {
    match target {
        "ts" | "python" => "_",
        "go" => "F",
        _ => "f",
    }
}

/// The declaration of a type with the usual names
fn decl(target: &str, d: &TypeDecl) -> String {
    let ctors: Vec<String> = positional(target, d).map(|(name, n)| format!("{}{}", name, positions(target, n))).collect();
    let head = format!("type {}{}", d.name, if is_node(d) { node(target) } else { "" });
    let one = format!("{} = {}", head, ctors.join(" | "));
    if ctors.is_empty() {
        head + "\n"
    } else if crate::fmt::doc::width(&one) <= crate::fmt::DEFAULT_WIDTH {
        one + "\n"
    } else {
        format!("{} =\n{}", head, edit::fill(&ctors, crate::fmt::DEFAULT_WIDTH))
    }
}

/// The usual fields of a variant type around the constructor's
fn node(target: &str) -> &'static str {
    match target {
        "ocaml" | "ts" | "rust" | "cpp" => " by kind at loc",
        "c" => " by kind in u at loc",
        "go" => " at Loc",
        _ => " at loc",
    }
}

/// The constructors whose fields have names in the host but not in the spec, with their number: the table should have these.
/// They have none in OCaml either, and need none in Rust
fn positional<'a>(target: &str, d: &'a TypeDecl) -> impl Iterator<Item = (&'a str, usize)> {
    let cs = match &d.kind {
        TypeKind::Variant(cs) if !matches!(target, "ocaml" | "rust") => &cs[..],
        _ => &[],
    };
    cs.iter().filter(|c| !matches!(c.payload, Payload::Record(_))).map(|c| (c.name.as_str(), c.payload.tys().len())).filter(|&(_, n)| n > 0)
}

/// `(_0, _1)`: fields without names in the spec, with those that the parser uses, to be edited
fn positions(target: &str, n: usize) -> String {
    if matches!(target, "ocaml" | "rust") {
        return String::new();
    }
    format!("({})", (0..n).map(|k| format!("{}{}", position(target), k)).collect::<Vec<_>>().join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::span::SourceFile;

    const SPEC: &str = "grammar T
type Lit = Int(string) | None_
type Op = Add | Sub
type Expr = Bin { op: Op, left: Expr } | Const(Lit) | Many(List<Expr>)
type Arg = { name: string, value: Option<Expr>, at: loc }
type Only = { args: List<Arg> }
token \"x\"
start s
rule s = | \"x\" -> Only { args: [] }
";

    fn read(table: &str) -> Result<HostTypes, String> {
        read_for("ocaml", table)
    }

    fn read_for(target: &str, table: &str) -> Result<HostTypes, String> {
        let c = crate::check("t.polypact", SPEC);
        let c = c.checked.unwrap_or_else(|| panic!("{:?}", c.diags));
        let mut diags = Diagnostics::new();
        let out = load(table, target, &c.types, &mut diags);
        let file = SourceFile::new("t.types", table);
        out.ok_or_else(|| diags.items.iter().map(|d| crate::diag::render_short(&file, d) + "\n").collect())
    }

    #[test]
    fn the_template_is_valid() {
        let c = crate::check("t.polypact", SPEC).checked.unwrap();
        let t = template("ocaml", "Syntax.Ast", &c.types);
        assert_eq!(
            t,
            "extern ocaml \"Syntax.Ast\"\n\ntype loc\ntype Lit by kind at loc\ntype Op\ntype Expr by kind at loc\ntype Arg\ntype Only\n"
        );
        let h = read(&t).unwrap();
        assert_eq!(h.types.iter().flatten().count(), 5);
        assert!(h.loc.is_some());
    }

    #[test]
    fn names_and_modules() {
        let h = read(
            "extern ocaml \"A\"\ntype loc = { line, column as col, end_line, end_column as end_col }\n// Without a location\ntype Lit = | Int as Integer | None_\nextern ocaml \"B.C\"\ntype Op as op_type = Add | Sub
type Expr by desc at loc = | Bin { op as in, left as \"let\" } as Binary | Const | Many",
        )
        .unwrap();
        let of = |n: &str| h.types.iter().flatten().find(|t| t.name.name == n).unwrap();
        assert_eq!((of("Lit").module.as_str(), of("Op").module.as_str()), ("A", "B.C"));
        assert!(of("Lit").tag.is_none() && of("Lit").loc.is_none());
        assert_eq!(of("Op").name.host(str::to_lowercase), "op_type");
        assert_eq!(of("Expr").name.host(str::to_lowercase), "expr");
        let HostKind::Variant(cs) = &of("Expr").kind else { panic!() };
        assert_eq!(cs[0].name.host.as_deref(), Some("Binary"));
        assert_eq!(cs[0].fields[0].host.as_deref(), Some("in"));
    }

    #[test]
    fn same_names_are_left_out() {
        let short = read("extern ocaml \"A\"\ntype loc = { column as col }\ntype Lit as lit_\ntype Op = Sub as Minus\ntype Expr by kind at loc = Bin { left as lhs }\ntype Arg = {}\ntype Only").unwrap();
        let long = read(
            "extern ocaml \"A\"\ntype loc = { line, column as col, end_line, end_column }\ntype Lit as lit_ = Int | None_\ntype Op = Add | Sub as Minus
type Expr by kind at loc = Bin { op, left as lhs } | Const | Many\ntype Arg = { name, value, at }\ntype Only = { args }",
        )
        .unwrap();
        // (Without the places in the tables)
        let show = |h: &HostTypes| {
            let names = |ns: &[Name]| ns.iter().map(|n| format!("{}:{:?} ", n.name, n.host)).collect::<String>();
            let of = |t: &HostType| match &t.kind {
                HostKind::Record(fs) => format!("{}{{ {}}}\n", names(std::slice::from_ref(&t.name)), names(fs)),
                HostKind::Variant(cs) => names(std::slice::from_ref(&t.name)) + &cs.iter().map(|c| format!("| {}{{ {}}}", names(std::slice::from_ref(&c.name)), names(&c.fields))).collect::<String>() + "\n",
            };
            h.types.iter().flatten().chain(&h.loc).map(of).collect::<String>()
        };
        assert_eq!(show(&short), show(&long));
    }

    #[test]
    fn fields_by_position() {
        let c = crate::check("t.polypact", SPEC).checked.unwrap();
        let t = template("python", "a.b", &c.types);
        assert_eq!(t, "extern python \"a.b\"\n\ntype loc\ntype Lit at loc = Int(_0)\ntype Op\ntype Expr at loc = Const(_0) | Many(_0)\ntype Arg\ntype Only\n");
        let h = read_for("python", &t).unwrap();
        assert!(h.types.iter().flatten().any(|t| t.loc.is_some() && t.tag.is_none()));
        let of = |braces: &str, target: &str| {
            let t = format!("extern {0} \"A\"\ntype loc = {{ line, column, end_line, end_column }}\ntype Lit {1} = Int | None_", target, braces);
            read_for(target, &t).err().unwrap_or_default()
        };
        assert_eq!(of("at at", "python"), "");
        assert_eq!(of("by kind at loc", "python"), "t.types:3:10: error: there is no `by` in this language, where each constructor has a type of its own: only `at`, with the field that has the location\n");
        let of = |lit: &str| read_for("python", &format!("extern python \"A\"\ntype Lit = {} | None_", lit)).err().unwrap_or_default();
        assert_eq!(of("Int(value) as Number"), "");
        assert_eq!(of("Int(a, b)"), "t.types:2:12: error: `Int` has 1 field(s) in the spec, not 2\n");
    }

    #[test]
    fn what_is_around_constructors() {
        let read = |target: &str, head: &str, lit: &str| {
            let t = format!("extern {}\ntype loc = {{ line, column, end_line, end_column }}\ntype Lit {} = {} | None_", head, lit.split('=').next().unwrap(), lit.split('=').nth(1).unwrap());
            let t = read_for(target, &t)?.types.into_iter().flatten().next().unwrap();
            let HostKind::Variant(cs) = &t.kind else { panic!() };
            let int = cs[0].name.host.clone();
            Ok::<_, String>((t.space, t.tag_type, t.union, int))
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(read("rust", "rust \"ast\"", "by desc: Desc at loc=Int"), Ok((None, some("Desc"), None, None)));
        assert_eq!(read("cpp", "cpp \"ast.hpp\" as ast", "by kind=Int as I"), Ok((some("ast"), None, None, some("I"))));
        assert_eq!(read("c", "c \"ast.h\" prefix My", "by kind in data at loc=Int as LIT_INT in num"), Ok((some("My"), None, some("data"), some("LIT_INT"))));
        for (target, head, clauses, want) in [
            ("cpp", "cpp \"ast.hpp\"", "by kind in u", "expected `extern` or `type`, found"),
            ("cpp", "cpp \"ast.hpp\"", "by kind: Desc", "expected `extern` or `type`, found"),
            ("cpp", "cpp \"ast.hpp\"", "at loc", "`by` is missing before `at`"),
            ("c", "c \"ast.h\"", "at loc", "`by` is missing before `at`"),
            ("c", "c \"ast.h\"", "", "write `type Lit by kind`"),
            ("ts", "ts \"./ast.ts\"", "", "write `type Lit by kind`"),
            ("rust", "rust \"ast\"", "at loc by kind", "`by` comes once, and before `at`"),
            ("go", "go \"ast\"", "by kind at Loc", "there is no `by` in this language"),
            ("rust", "rust \"ast\"", "{ kind, loc }", "the fields of a record are in braces after `=`"),
        ] {
            let e = read(target, head, &format!("{}=Int", clauses)).unwrap_err();
            assert!(e.contains(want), "{} {}: {}", target, clauses, e);
        }
        assert_eq!(read("rust", "rust \"ast\"", "by type=Int as Int { x }").unwrap_err(), "t.types:3:31: error: the fields come before `as`, as in `Bin { left as lhs } as Binary`\n");
    }

    #[test]
    fn mistakes() {
        for (table, want) in [
            ("type Op = Add | Sub", "t.types:1:1: error: the module of the type is missing: a table starts with `extern ocaml \"Module\"`\n"),
            ("extern python \"a\"", "t.types:1:8: error: the table is for `python`, not for the target `ocaml`\n"),
            ("extern \"A\"", "t.types:1:8: error: expected the language of the module, found string \"A\"\n"),
            ("extern ocaml A", "t.types:1:14: error: expected the module that has the types, as a string, found identifier `A`\n"),
            ("extern ocaml \"A\"\ntype Op = Add | Mul", "t.types:2:17: error: `Op` has no constructor `Mul` in the spec\n"),
            ("extern ocaml \"A\"\ntype Op = Add | Add as Plus", "t.types:2:17: error: the constructor `Add` is there twice\n"),
            ("extern ocaml \"A\"\ntype Arg by kind at loc", "t.types:2:13: error: a record has no `by` and `at`: its fields are in braces after `=`\n"),
            ("extern ocaml \"A\"\ntype Nope = X", "t.types:2:6: error: the spec has no type `Nope`\n"),
            ("extern ocaml \"A\"\ntype Op = Add | Sub\ntype Op = Add | Sub", "t.types:3:6: error: `Op` is in the table twice\n"),
            ("extern ocaml \"A\"\ntype Op by kind at loc = Add | Sub", "t.types:2:12: error: no constructor of `Op` has fields, so its values have no location\n"),
            ("extern ocaml \"A\"\ntype Op = { a }", "t.types:2:6: error: `Op` is a variant type in the spec, not a record\n"),
            ("extern ocaml \"A\"\ntype Only = { args }", "t.types:2:6: error: `Only` contains `Arg`, which is not in the table\n"),
            ("extern ocaml \"A\"\ntype Lit by kind at loc = Int | None_", "t.types:2:6: error: `Lit` has a location, but `loc` is not in the table\n"),
            ("extern ocaml \"A\"\ntype Lit at loc = Int | None_", "t.types:2:10: error: a record with the constructor in a field has the location in another: `by kind at loc`, with the names of these fields\n"),
            ("extern ocaml \"A\"\ntype Lit = Int { a } | None_", "t.types:2:12: error: the fields of `Int` have no names in the spec\n"),
            ("extern ocaml \"A\"\ntype loc = { row }", "t.types:2:14: error: `loc` has no field `row` in the spec\n"),
            ("extern ocaml \"A\"\ntype SyntaxError = { a }", "t.types:2:6: error: `SyntaxError` is a type of polypact, which is always generated\n"),
        ] {
            assert_eq!(read(table).unwrap_err(), want, "{}", table);
        }
    }
}
