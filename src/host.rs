//! Tables that say which types of a spec the host's code has already (`polypact build --types FILE`): the generated parser
//! makes values of those, and defines the others.
//!
//! ```text
//! extern ocaml "Syntax.Ast"
//!
//! type loc = { line, column as col, end_line, end_column as end_col }
//!
//! type Expr { kind as desc, loc } = Binary { left as lhs } as BinOp
//! type Case as match_case
//! ```
//!
//! A table is for the target that `extern` names. The names are those of the spec. `as` gives the host's, where it is
//! not what the backend makes of the spec's. What has the same name can be left out: a field, a constructor, or all that is
//! after the name of the type.
//! A variant type without `{ kind, loc }` has no location in the host.

pub mod edit;

use crate::diag::Diagnostics;
use crate::elab::types::{Payload, Ty, TypeDecl, TypeId, TypeKind, TypeTable};
use crate::lexer::{Tok, Token};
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
    /// What the names of the module start with: `extern cpp "ast.hpp" as ast` (the namespace; for C, the prefix)
    pub space: Option<String>,
    /// The names of the fields of a variant type that say which constructor it is (OCaml, Rust and C++, where a value is
    /// a record of the constructor and the location, TypeScript and C), and where: `{ kind, loc }`
    pub tag: Option<Name>,
    pub loc: Option<Name>,
    /// Rust: the enum of the constructors, `{ kind: Desc, loc }`
    pub tag_type: Option<String>,
    /// C: the union of the constructors, `{ kind, u, loc }`. None: it has no name
    pub union: Option<Name>,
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
}

/// The declarations of a table. None: there are errors
pub fn parse(src: &str, target: &str, diags: &mut Diagnostics) -> Option<Vec<HostType>> {
    let toks = crate::lexer::lex(src, diags);
    if diags.has_errors() {
        return None;
    }
    Parser { target, toks, i: 0, diags }.table()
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

    /// C: `EXPR_BINARY.bin`, a constant and a member of the union
    fn member(&mut self, n: &mut Name) -> Option<()> {
        if let (Some(host), "c", Tok::Dot) = (&mut n.host, self.target, self.tok()) {
            self.next();
            *host += &format!(".{}", self.host_name()?);
        }
        Some(())
    }

    /// What is around the constructors: `{ kind, loc }`, for Rust also `{ kind: Desc, loc }`
    fn parts(&mut self, tag_type: &mut Option<String>) -> Option<Vec<Name>> {
        if self.target != "rust" {
            return self.names();
        }
        self.expect(Tok::LBrace)?;
        let mut out = vec![];
        while !self.eat(&Tok::RBrace) {
            out.push(self.name("the name of a field")?);
            if out.last().is_some_and(|n| n.name == "kind") && self.eat(&Tok::Colon) {
                *tag_type = Some(self.host_name()?);
            }
            if !self.eat(&Tok::Comma) {
                self.expect(Tok::RBrace)?;
                break;
            }
        }
        Some(out)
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
                if matches!(self.target, "cpp" | "c") && self.is_word("as") {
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
        let at = self.span();
        let (mut tag, mut loc, mut tag_type, mut union) = (None, None, None, None);
        if *self.tok() == Tok::LBrace {
            let parts = self.parts(&mut tag_type)?;
            let names: Vec<&str> = parts.iter().map(|n| n.name.as_str()).collect();
            let (ok, what) = match self.target {
                "ocaml" => (names == ["kind", "loc"], "these are the fields with the constructor and the location: `{ kind, loc }`, with `as` if they have other names"),
                "ts" => (
                    [&["kind"][..], &["kind", "loc"]].contains(&&names[..]),
                    "these are the fields with the name of the constructor and the location: `{ kind, loc }`, or `{ kind }` if there is no location, with `as` if they have other names",
                ),
                "rust" | "cpp" => (
                    [&["kind"][..], &["kind", "loc"]].contains(&&names[..]),
                    "these are the fields with the constructor and the location: `{ kind, loc }` or `{ kind }`, with `as` if they have other names",
                ),
                "c" => (
                    [&["kind"][..], &["kind", "u"], &["kind", "loc"], &["kind", "u", "loc"]].contains(&&names[..]),
                    "these are the fields with the constant of the constructor, the union and the location: `{ kind, u, loc }`, with `as` if they have other names, without `u` if the union has no name, and without `loc` if there is no location",
                ),
                _ => (names == ["loc"], "this is the field with the location: `{ loc }`, with `as` if it has another name"),
            };
            if !ok {
                self.diags.error(at, what);
                return None;
            }
            for n in parts {
                let part = match &n.name[..] {
                    "loc" => &mut loc,
                    "u" => &mut union,
                    _ => &mut tag,
                };
                *part = Some(n);
            }
        }
        if !self.eat(&Tok::Eq) {
            // All names are the same. (`load` makes a record of it if it is one)
            return Some(HostType { module, space: None, name, tag, loc, tag_type, union, kind: HostKind::Variant(vec![]) });
        }
        if *self.tok() == Tok::LBrace {
            if tag.is_some() || loc.is_some() {
                self.diags.error(at, "a record has no `{ .. }` here: its fields are all in the braces after `=`");
                return None;
            }
            return Some(HostType { module, space: None, name, tag, loc, tag_type, union, kind: HostKind::Record(self.names()?) });
        }
        self.eat(&Tok::Bar);
        let mut ctors = vec![];
        loop {
            let mut name = self.plain_name("the name of a constructor")?;
            let fields = if *self.tok() == Tok::LBrace { self.names()? } else { vec![] };
            let positions = if *self.tok() == Tok::LParen { self.positions()? } else { vec![] };
            self.rename(&mut name)?;
            self.member(&mut name)?;
            ctors.push(HostCtor { name, fields, positions });
            if !self.eat(&Tok::Bar) {
                break;
            }
        }
        Some(HostType { module, space: None, name, tag, loc, tag_type, union, kind: HostKind::Variant(ctors) })
    }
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
            if let Some(n) = t.tag.as_ref().or(t.loc.as_ref()) {
                diags.error(n.span, "a record has no `{ .. }` here: its fields are in braces after `=`");
            }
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
                *have = names.into_iter().map(|n| have.iter().find(|c| c.name == n).cloned().unwrap_or(HostCtor { name: n, fields: vec![], positions: vec![] })).collect();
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
                if target == "ts" && t.tag.is_none() && is_node(d) {
                    diags.error(span, format!("the table does not say which field of `{0}` has the name of the constructor: write `type {0} {{ kind }} =`, with `as` if it has another name", name));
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

/// The usual names of the fields of a variant type around the constructor's
fn node(target: &str) -> &'static str {
    match target {
        "ocaml" | "ts" | "rust" | "cpp" => " { kind, loc }",
        "c" => " { kind, u, loc }",
        _ => " { loc }",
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
            "extern ocaml \"Syntax.Ast\"\n\ntype loc\ntype Lit { kind, loc }\ntype Op\ntype Expr { kind, loc }\ntype Arg\ntype Only\n"
        );
        let h = read(&t).unwrap();
        assert_eq!(h.types.iter().flatten().count(), 5);
        assert!(h.loc.is_some());
    }

    #[test]
    fn names_and_modules() {
        let h = read(
            "extern ocaml \"A\"\ntype loc = { line, column as col, end_line, end_column as end_col }\n// Without a location\ntype Lit = | Int as Integer | None_\nextern ocaml \"B.C\"\ntype Op as op_type = Add | Sub
type Expr { kind as desc, loc } = | Bin { op as in, left as \"let\" } as Binary | Const | Many",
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
        let short = read("extern ocaml \"A\"\ntype loc = { column as col }\ntype Lit as lit_\ntype Op = Sub as Minus\ntype Expr { kind, loc } = Bin { left as lhs }\ntype Arg = {}\ntype Only").unwrap();
        let long = read(
            "extern ocaml \"A\"\ntype loc = { line, column as col, end_line, end_column }\ntype Lit as lit_ = Int | None_\ntype Op = Add | Sub as Minus
type Expr { kind, loc } = Bin { op, left as lhs } | Const | Many\ntype Arg = { name, value, at }\ntype Only = { args }",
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
        assert_eq!(t, "extern python \"a.b\"\n\ntype loc\ntype Lit { loc } = Int(_0)\ntype Op\ntype Expr { loc } = Const(_0) | Many(_0)\ntype Arg\ntype Only\n");
        let h = read_for("python", &t).unwrap();
        assert!(h.types.iter().flatten().any(|t| t.loc.is_some() && t.tag.is_none()));
        let of = |braces: &str, target: &str| {
            let t = format!("extern {0} \"A\"\ntype loc = {{ line, column, end_line, end_column }}\ntype Lit {1} = Int | None_", target, braces);
            read_for(target, &t).err().unwrap_or_default()
        };
        assert_eq!(of("{ loc as at }", "python"), "");
        assert_eq!(of("{ kind, loc }", "python"), "t.types:3:10: error: this is the field with the location: `{ loc }`, with `as` if it has another name\n");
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
            Ok::<_, String>((t.space, t.tag_type, t.union.map(|n| n.host(|n| n.to_string())), int))
        };
        let some = |s: &str| Some(s.to_string());
        assert_eq!(read("rust", "rust \"ast\"", "{ kind as desc: Desc, loc }=Int"), Ok((None, some("Desc"), None, None)));
        assert_eq!(read("cpp", "cpp \"ast.hpp\" as ast", "{ kind }=Int as I"), Ok((some("ast"), None, None, some("I"))));
        assert_eq!(read("c", "c \"ast.h\" as My", "{ kind, u as data, loc }=Int as LIT_INT.num"), Ok((some("My"), None, some("data"), some("LIT_INT.num"))));
        assert!(read("cpp", "cpp \"ast.hpp\"", "{ kind, u, loc }=Int").unwrap_err().contains("`{ kind, loc }` or `{ kind }`"));
        assert!(read("cpp", "cpp \"ast.hpp\"", "{ kind: Desc }=Int").unwrap_err().contains("expected `}`, found `:`"));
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
            ("extern ocaml \"A\"\ntype Arg { kind, loc }", "t.types:2:12: error: a record has no `{ .. }` here: its fields are in braces after `=`\n"),
            ("extern ocaml \"A\"\ntype Nope = X", "t.types:2:6: error: the spec has no type `Nope`\n"),
            ("extern ocaml \"A\"\ntype Op = Add | Sub\ntype Op = Add | Sub", "t.types:3:6: error: `Op` is in the table twice\n"),
            ("extern ocaml \"A\"\ntype Op { kind, loc } = Add | Sub", "t.types:2:11: error: no constructor of `Op` has fields, so its values have no location\n"),
            ("extern ocaml \"A\"\ntype Op = { a }", "t.types:2:6: error: `Op` is a variant type in the spec, not a record\n"),
            ("extern ocaml \"A\"\ntype Only = { args }", "t.types:2:6: error: `Only` contains `Arg`, which is not in the table\n"),
            ("extern ocaml \"A\"\ntype Lit { kind, loc } = Int | None_", "t.types:2:6: error: `Lit` has a location, but `loc` is not in the table\n"),
            ("extern ocaml \"A\"\ntype Lit { loc } = Int | None_", "t.types:2:10: error: these are the fields with the constructor and the location: `{ kind, loc }`, with `as` if they have other names\n"),
            ("extern ocaml \"A\"\ntype Lit = Int { a } | None_", "t.types:2:12: error: the fields of `Int` have no names in the spec\n"),
            ("extern ocaml \"A\"\ntype loc = { row }", "t.types:2:14: error: `loc` has no field `row` in the spec\n"),
            ("extern ocaml \"A\"\ntype SyntaxError = { a }", "t.types:2:6: error: `SyntaxError` is a type of polypact, which is always generated\n"),
        ] {
            assert_eq!(read(table).unwrap_err(), want, "{}", table);
        }
    }
}
