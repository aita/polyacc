//! Tables that say which types of a spec the host's code has already (`polypact build --types FILE`): the generated parser
//! makes values of those, and defines the others.
//!
//! ```text
//! extern ocaml "Syntax.Ast"
//!
//! type loc = { line, column as col, end_line, end_column as end_col }
//!
//! type Expr { kind as desc, loc } =
//!   | BoolOp | Name
//!   | Binary { op, left as lhs } as BinOp
//!
//! type Case as match_case = { pattern, guard }
//! ```
//!
//! A table is for the target that `extern` names. The names are those of the spec. `as` gives the host's, where it is
//! not what the backend makes of the spec's.
//! A variant type without `{ kind, loc }` has no location in the host.

use crate::diag::Diagnostics;
use crate::elab::types::{Payload, Ty, TypeDecl, TypeId, TypeKind, TypeTable};
use crate::lexer::{Tok, Token};
use crate::span::Span;
use std::collections::HashSet;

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
}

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
    /// Of a variant type whose values are records of the constructor and the location: the names of these two
    pub node: Option<[Name; 2]>,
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
            // (Any word: `in` and `_1` can be names in the host. What the backend cannot write, it refuses)
            let s = match self.tok() {
                Tok::LIdent(s) | Tok::UIdent(s) | Tok::Str(s) => s.clone(),
                Tok::Kw(k) => format!("{:?}", k).to_lowercase(),
                _ => return self.expected("the name in the host's code"),
            };
            self.next();
            n.host = Some(s);
        }
        Some(())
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

    fn table(&mut self) -> Option<Vec<HostType>> {
        let mut out = vec![];
        let mut module = None;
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
                module = Some(s);
            } else if self.is_word("type") {
                let Some(m) = &module else {
                    self.diags.error(self.span(), format!("the module of the type is missing: a table starts with `extern {} \"Module\"`", self.target));
                    return None;
                };
                let m = m.clone();
                self.next();
                out.push(self.decl(m)?);
            } else {
                return self.expected("`extern` or `type`");
            }
        }
        Some(out)
    }

    fn decl(&mut self, module: String) -> Option<HostType> {
        let name = self.name("the name of a type")?;
        let at = self.span();
        let node = if *self.tok() == Tok::LBrace {
            let parts = self.names()?;
            match <[Name; 2]>::try_from(parts) {
                Ok(p) if p[0].name == "kind" && p[1].name == "loc" => Some(p),
                _ => {
                    self.diags.error(at, "these are the fields with the constructor and the location: `{ kind, loc }`, with `as` if they have other names");
                    return None;
                }
            }
        } else {
            None
        };
        self.expect(Tok::Eq)?;
        if *self.tok() == Tok::LBrace {
            if node.is_some() {
                self.diags.error(at, "a record has no `{ kind, loc }`: its fields are all in the braces after `=`");
                return None;
            }
            return Some(HostType { module, name, node, kind: HostKind::Record(self.names()?) });
        }
        self.eat(&Tok::Bar);
        let mut ctors = vec![];
        loop {
            let mut name = self.plain_name("the name of a constructor")?;
            let fields = if *self.tok() == Tok::LBrace { self.names()? } else { vec![] };
            self.rename(&mut name)?;
            ctors.push(HostCtor { name, fields });
            if !self.eat(&Tok::Bar) {
                break;
            }
        }
        Some(HostType { module, name, node, kind: HostKind::Variant(ctors) })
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
    for t in decls {
        let (name, span) = (&t.name.name, t.name.span);
        if name == "loc" {
            match &t.kind {
                HostKind::Record(fs) => same_names(fs, &LOC_PARTS, "loc", "field", span, diags),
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
        match (&t.kind, &d.kind) {
            (HostKind::Record(have), TypeKind::Record(want)) => {
                same_names(have, &want.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), name, "field", span, diags);
            }
            (HostKind::Variant(have), TypeKind::Variant(want)) => {
                let names: Vec<Name> = have.iter().map(|c| c.name.clone()).collect();
                same_names(&names, &want.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), name, "constructor", span, diags);
                for c in have.iter().filter(|c| !c.fields.is_empty()) {
                    match want.iter().find(|w| w.name == c.name.name).map(|w| &w.payload) {
                        Some(Payload::Record(fs)) => {
                            same_names(&c.fields, &fs.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), &c.name.name, "field", c.name.span, diags);
                        }
                        Some(_) => diags.error(c.name.span, format!("the fields of `{}` have no names in the spec", c.name.name)),
                        None => {}
                    }
                }
                if let (Some([k, _]), false) = (&t.node, is_node(d)) {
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
        if t.node.is_some() && out.loc.is_none() {
            diags.error(t.name.span, format!("`{}` has a location, but `loc` is not in the table", d.name));
        }
    }
    (!diags.has_errors()).then_some(out)
}

/// The names are those of the spec, each once, in any order
fn same_names(have: &[Name], want: &[&str], of: &str, what: &str, span: Span, diags: &mut Diagnostics) {
    let mut seen = HashSet::new();
    for n in have {
        if !want.contains(&n.name.as_str()) {
            diags.error(n.span, format!("`{}` has no {} `{}` in the spec", of, what, n.name));
        } else if !seen.insert(&n.name) {
            diags.error(n.span, format!("the {} `{}` is there twice", what, n.name));
        }
    }
    let missing: Vec<String> = want.iter().filter(|w| !have.iter().any(|n| n.name == **w)).map(|w| format!("`{}`", w)).collect();
    if !missing.is_empty() {
        diags.error(span, format!("`{}` lacks the {}{} {}", of, what, if missing.len() == 1 { "" } else { "s" }, missing.join(", ")));
    }
}

/// The table that says that `module` has all types of a spec, with the usual names, to be edited
pub fn template(target: &str, module: &str, types: &TypeTable) -> String {
    let mut out = format!("extern {} {:?}\n\ntype loc = {{ {} }}\n", target, module, LOC_PARTS.join(", "));
    for d in types.decls.iter().filter(|d| !d.builtin) {
        out += &decl(d);
    }
    out
}

/// `a, b, c`, in lines of up to 100 columns that start with `indent`
fn fill(items: &[String], indent: &str, first: &str, sep: &str) -> String {
    let mut out = String::new();
    let mut line = format!("{}{}", indent, first);
    for (k, x) in items.iter().enumerate() {
        let x = if k == 0 { x.clone() } else { format!("{}{}", sep, x) };
        if line.len() + x.len() > 100 && k > 0 {
            out += &format!("{}\n", line.trim_end());
            line = format!("{}{}", indent, x.trim_start());
        } else {
            line += &x;
        }
    }
    format!("{}{}\n", out, line)
}

fn decl(d: &TypeDecl) -> String {
    match &d.kind {
        TypeKind::Record(fs) => {
            let names: Vec<String> = fs.iter().map(|f| f.name.clone()).collect();
            let one = format!("\ntype {} = {{ {} }}\n", d.name, names.join(", "));
            if one.len() <= 102 {
                return one;
            }
            let all: String = names.iter().map(|n| format!("  {},\n", n)).collect();
            format!("\ntype {} = {{\n{}}}\n", d.name, all)
        }
        TypeKind::Variant(cs) => {
            let ctors: Vec<String> = cs
                .iter()
                .map(|c| match &c.payload {
                    Payload::Record(fs) => format!("{} {{ {} }}", c.name, fs.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(", ")),
                    _ => c.name.clone(),
                })
                .collect();
            format!("\ntype {}{} =\n{}", d.name, if is_node(d) { " { kind, loc }" } else { "" }, fill(&ctors, "  ", "| ", " | "))
        }
        TypeKind::Pending => String::new(),
    }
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
        let c = crate::check("t.polypact", SPEC);
        let c = c.checked.unwrap_or_else(|| panic!("{:?}", c.diags));
        let mut diags = Diagnostics::new();
        let out = load(table, "ocaml", &c.types, &mut diags);
        let file = SourceFile::new("t.types", table);
        out.ok_or_else(|| diags.items.iter().map(|d| crate::diag::render_short(&file, d) + "\n").collect())
    }

    #[test]
    fn the_template_is_valid() {
        let c = crate::check("t.polypact", SPEC).checked.unwrap();
        let t = template("ocaml", "Syntax.Ast", &c.types);
        assert_eq!(
            t,
            "extern ocaml \"Syntax.Ast\"\n\ntype loc = { line, column, end_line, end_column }\n\ntype Lit { kind, loc } =\n  | Int | None_\n
type Op =\n  | Add | Sub\n\ntype Expr { kind, loc } =\n  | Bin { op, left } | Const | Many\n\ntype Arg = { name, value, at }\n\ntype Only = { args }\n"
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
        assert!(of("Lit").node.is_none());
        assert_eq!(of("Op").name.host(str::to_lowercase), "op_type");
        assert_eq!(of("Expr").name.host(str::to_lowercase), "expr");
        let HostKind::Variant(cs) = &of("Expr").kind else { panic!() };
        assert_eq!(cs[0].name.host.as_deref(), Some("Binary"));
        assert_eq!(cs[0].fields[0].host.as_deref(), Some("in"));
    }

    #[test]
    fn mistakes() {
        for (table, want) in [
            ("type Op = Add | Sub", "t.types:1:1: error: the module of the type is missing: a table starts with `extern ocaml \"Module\"`\n"),
            ("extern python \"a\"", "t.types:1:8: error: the table is for `python`, not for the target `ocaml`\n"),
            ("extern \"A\"", "t.types:1:8: error: expected the language of the module, found string \"A\"\n"),
            ("extern ocaml A", "t.types:1:14: error: expected the module that has the types, as a string, found identifier `A`\n"),
            ("extern ocaml \"A\"\ntype Op = Add | Mul", "t.types:2:17: error: `Op` has no constructor `Mul` in the spec\nt.types:2:6: error: `Op` lacks the constructor `Sub`\n"),
            ("extern ocaml \"A\"\ntype Nope = X", "t.types:2:6: error: the spec has no type `Nope`\n"),
            ("extern ocaml \"A\"\ntype Op = Add | Sub\ntype Op = Add | Sub", "t.types:3:6: error: `Op` is in the table twice\n"),
            ("extern ocaml \"A\"\ntype Op { kind, loc } = Add | Sub", "t.types:2:11: error: no constructor of `Op` has fields, so its values have no location\n"),
            ("extern ocaml \"A\"\ntype Op = { a }", "t.types:2:6: error: `Op` is a variant type in the spec, not a record\n"),
            ("extern ocaml \"A\"\ntype Only = { args }", "t.types:2:6: error: `Only` contains `Arg`, which is not in the table\n"),
            ("extern ocaml \"A\"\ntype Lit { kind, loc } = Int | None_", "t.types:2:6: error: `Lit` has a location, but `loc` is not in the table\n"),
            ("extern ocaml \"A\"\ntype Lit { loc } = Int | None_", "t.types:2:10: error: these are the fields with the constructor and the location: `{ kind, loc }`, with `as` if they have other names\n"),
            ("extern ocaml \"A\"\ntype Lit = Int { a } | None_", "t.types:2:12: error: the fields of `Int` have no names in the spec\n"),
            ("extern ocaml \"A\"\ntype loc = { line }", "t.types:2:6: error: `loc` lacks the fields `column`, `end_line`, `end_column`\n"),
            ("extern ocaml \"A\"\ntype SyntaxError = { a }", "t.types:2:6: error: `SyntaxError` is a type of polypact, which is always generated\n"),
        ] {
            assert_eq!(read(table).unwrap_err(), want, "{}", table);
        }
    }
}
