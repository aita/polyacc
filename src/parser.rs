//! Recursive-descent parser for `.polypact` specs. On error, skips to the next declaration and continues.

use crate::ast::*;
use crate::diag::{Diagnostic, Diagnostics};
use crate::lexer::{Kw, Tok, Token};
use crate::span::{Span, Spanned};

/// A syntax error, already reported as a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reported;

type PResult<T> = Result<T, Reported>;

/// The arguments of a call: positional, keyword (`loc: e`), and the span of the closing `)`
type CallArgs = (Vec<Expr>, Vec<(Name, Expr)>, Span);

/// The layout: a line goes on with what is above it only if it is indented more than a column, that
/// of the declaration, of the `|` of the alternative or arm, or of the lines of the block it is in.
#[derive(Clone, Copy)]
struct Edge {
    /// -1 for the start of the file
    col: i64,
    /// The column of the lines of a block. The next one starts there, and also a `|`, `then`,
    /// `else`, `with` or `in` that goes on with the line above
    block: bool,
}

const FILE: Edge = Edge { col: -1, block: false };
const DECL: Edge = Edge { col: 0, block: false };

pub struct Parser<'d> {
    toks: Vec<Token>,
    pos: usize,
    diags: &'d mut Diagnostics,
    /// Declarations made by attributes (`#[missing = ...]`), added after the declaration they are on
    extra: Vec<Decl>,
    /// In a `match` arm (outside brackets), where `|` starts the next arm instead of being the
    /// bitwise or: `| A -> (a | b) | B -> c`
    in_arm: bool,
    /// What the lines have to be indented more than here (see [`Parser::hidden`])
    edge: Edge,
    /// A token at the column of `edge` that starts a step of its block, and is read
    anchor: usize,
    /// How many of the lists of `|` open here have no `|` yet at the start of a line
    unplaced: usize,
    /// The brackets open at the cursor: `edge`, `in_arm` and `unplaced` outside of each
    brackets: Vec<(Edge, bool, usize)>,
    /// Inside a group `( ... | ... )` of an alternative
    in_group: bool,
    /// In the value of a `token`, where `$text` is available
    in_token: bool,
    /// Expressions, patterns, types, ... open at the cursor
    depth: usize,
    /// The height of the tree of what was read last inside the innermost of them
    height: usize,
}

/// Tokens that go on with the line above at its own column: no step of a block starts so
fn goes_on(t: &Tok) -> bool {
    matches!(t, Tok::Bar | Tok::Comma | Tok::Kw(Kw::Then | Kw::Else | Kw::With | Kw::In))
}

const INDENT: &str = "a line that goes on with the one above has to be indented more; the steps of a block stand below each other";

/// Expressions, patterns, types, symbols and conditions nested deeper than this are an error: the
/// passes over them recurse. (The deepest expression of the C grammar has 33 levels; each `else if`
/// and each operator of `a + b + c` is one.)
pub const MAX_NESTING: usize = 500;

pub fn parse(toks: Vec<Token>, diags: &mut Diagnostics) -> Option<Spec> {
    Parser::new(toks, diags).spec(false).ok()
}

/// Parse a file that may be only a part, to be imported: without the line `grammar <Name>`.
pub fn parse_part(toks: Vec<Token>, diags: &mut Diagnostics) -> Option<Spec> {
    Parser::new(toks, diags).spec(true).ok()
}

/// Parse one expression (`polypact run --init`).
pub fn parse_expr(toks: Vec<Token>, diags: &mut Diagnostics) -> Option<Expr> {
    let mut p = Parser::new(toks, diags);
    let e = p.expr().ok()?;
    p.expect(&Tok::Eof, "the end of the expression").ok()?;
    Some(e)
}

/// An attribute, `#[...]`. Those that change how the grammar is built become declarations or
/// fields of the AST here; the others (`name`, `when`, `prefer`) stay annotations.
enum Attr {
    Ann(Annotation),
    /// `#[inline]`
    Inline(Span),
    /// `#[prec(UMINUS)]`
    Prec(SymRef, Span),
    /// `#[glr]`
    Glr(Span),
    /// `#[expect(2)]`
    Expect(i64, Span),
    /// `#[repair]`
    Repair(Span),
    /// `#[missing = e]`
    Missing(Expr, Span),
    /// `#[features(gnu, std = c11)]`
    Features(Vec<(Name, Option<Name>)>, Span),
    /// `#[default(c17)]`
    Default(Name, Span),
}

impl Attr {
    fn span(&self) -> Span {
        match self {
            Attr::Ann(a) => a.span,
            Attr::Inline(s) | Attr::Prec(_, s) | Attr::Glr(s) | Attr::Expect(_, s) | Attr::Repair(s) | Attr::Missing(_, s) | Attr::Features(_, s) | Attr::Default(_, s) => *s,
        }
    }

    fn show(&self) -> &'static str {
        match self {
            Attr::Ann(_) => "this attribute",
            Attr::Inline(_) => "`#[inline]`",
            Attr::Prec(..) => "`#[prec(...)]`",
            Attr::Glr(_) => "`#[glr]`",
            Attr::Expect(..) => "`#[expect(...)]`",
            Attr::Repair(_) => "`#[repair]`",
            Attr::Missing(..) => "`#[missing = ...]`",
            Attr::Features(..) => "`#[features(...)]`",
            Attr::Default(..) => "`#[default(...)]`",
        }
    }

    /// Where the attribute goes, for an error that it is elsewhere
    fn place(&self) -> &'static str {
        match self {
            Attr::Ann(a) if a.name.node == "when" => "rules, alternatives, tokens, skips and lexical contexts",
            Attr::Ann(a) if matches!(a.name.node.as_str(), "enter" | "leave") => "tokens and skips",
            Attr::Ann(a) if a.name.node == "prefer" => "alternatives",
            Attr::Ann(_) => "rules",
            Attr::Inline(_) => "rules",
            Attr::Prec(..) => "alternatives, after `|`",
            Attr::Glr(_) | Attr::Expect(..) | Attr::Repair(_) => "the grammar: write it before `grammar`",
            Attr::Missing(..) => "rules and tokens",
            Attr::Features(..) => "tests",
            Attr::Default(..) => "features",
        }
    }
}

impl<'d> Parser<'d> {
    fn new(toks: Vec<Token>, diags: &'d mut Diagnostics) -> Parser<'d> {
        Parser { toks, pos: 0, diags, extra: Vec::new(), in_arm: false, edge: FILE, anchor: usize::MAX, unplaced: 0, brackets: Vec::new(), in_group: false, in_token: false, depth: 0, height: 0 }
    }

    // ---------- Primitives ----------

    /// Whether the layout ends what is being read before token `i`
    fn hidden(&self, i: usize) -> bool {
        let t = &self.toks[i];
        if !t.first || i == self.anchor || matches!(t.tok, Tok::Eof | Tok::RParen | Tok::RBracket | Tok::RBrace) {
            return false;
        }
        let col = t.col as i64;
        col < self.edge.col || col == self.edge.col && !(self.edge.block && goes_on(&t.tok))
    }

    /// The token at the cursor, or [`Tok::Outdent`] if it is on a line that does not belong here
    fn peek(&self) -> &Tok {
        self.peek_at(0)
    }

    fn peek_at(&self, n: usize) -> &Tok {
        let last = self.toks.len() - 1;
        if (self.pos..=self.pos + n).any(|i| self.hidden(i.min(last))) {
            return &Tok::Outdent;
        }
        &self.toks[(self.pos + n).min(last)].tok
    }

    /// Whether token `i` starts the next line of the block
    fn next_line(&self, i: usize) -> bool {
        let t = &self.toks[i.min(self.toks.len() - 1)];
        self.edge.block && t.first && t.col as i64 == self.edge.col && self.hidden(i)
    }

    fn span(&self) -> Span {
        self.toks[self.pos].span
    }

    fn prev_span(&self) -> Span {
        if self.pos == 0 {
            self.span()
        } else {
            self.toks[self.pos - 1].span
        }
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        match t.tok {
            Tok::LParen | Tok::LBracket | Tok::LBrace => {
                self.brackets.push((self.edge, self.in_arm, self.unplaced));
                self.edge = if self.edge.col < 0 { FILE } else { DECL };
                (self.in_arm, self.unplaced) = (false, 0);
            }
            Tok::RParen | Tok::RBracket | Tok::RBrace => {
                if let Some(outer) = self.brackets.pop() {
                    (self.edge, self.in_arm, self.unplaced) = outer;
                }
            }
            _ => {}
        }
        t
    }

    fn at(&self, t: &Tok) -> bool {
        self.peek() == t
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn err<T>(&mut self, what: &str) -> PResult<T> {
        let d = Diagnostic::error(self.span(), format!("expected {}, found {}", what, self.found()));
        self.diags.push(if self.at(&Tok::Outdent) && self.toks[self.pos].col > 0 { d.note(INDENT) } else { d });
        Err(Reported)
    }

    /// What is at the cursor, for an error
    fn found(&self) -> String {
        match self.peek() {
            Tok::Outdent if self.toks[self.pos].col == 0 => "the next declaration".to_string(),
            t => t.describe(),
        }
    }

    fn expect(&mut self, t: &Tok, what: &str) -> PResult<Span> {
        if self.at(t) {
            Ok(self.bump().span)
        } else {
            self.err(what)
        }
    }

    /// Reads something inside what is being read, unless that nests too deeply.
    fn nested<T>(&mut self, read: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let outer = std::mem::take(&mut self.height);
        self.wrap(0)?;
        self.depth += 1;
        let r = read(self);
        self.depth -= 1;
        self.wrap(1)?;
        self.height = self.height.max(outer);
        r
    }

    /// Counts `n` more levels around what was just read.
    fn wrap(&mut self, n: usize) -> PResult<()> {
        self.height += n;
        if self.depth + self.height > MAX_NESTING {
            // Once: the levels outside would say it again
            let sp = self.span();
            self.height = 0;
            self.diags.error(sp, format!("this is nested too deeply (more than {} levels)", MAX_NESTING));
            return Err(Reported);
        }
        Ok(())
    }

    fn lident(&mut self, what: &str) -> PResult<Name> {
        if let Tok::LIdent(s) = self.peek().clone() {
            let sp = self.bump().span;
            Ok(Spanned::new(s, sp))
        } else {
            self.err(what)
        }
    }

    fn uident(&mut self, what: &str) -> PResult<Name> {
        if let Tok::UIdent(s) = self.peek().clone() {
            let sp = self.bump().span;
            Ok(Spanned::new(s, sp))
        } else {
            self.err(what)
        }
    }

    /// A declaration starts at the beginning of a line, and nothing else but a closing bracket does
    fn at_decl_start(&self) -> bool {
        let t = &self.toks[self.pos];
        t.tok == Tok::Eof || t.first && t.col == 0 && !matches!(t.tok, Tok::RParen | Tok::RBracket | Tok::RBrace)
    }

    /// Whether the declaration at the cursor starts with `word`, which is a keyword only there
    fn at_word(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::LIdent(s) if s == word)
    }

    /// To the next declaration, after an error in the one that starts at `decl_start`
    fn recover(&mut self, decl_start: usize) {
        if self.pos == decl_start && self.toks[self.pos].tok != Tok::Eof {
            self.pos += 1;
        }
        while !self.at_decl_start() {
            self.pos += 1;
        }
    }

    // ---------- Declarations ----------

    /// Whether `grammar` comes next, after attributes
    fn at_grammar(&self) -> bool {
        let mut k = self.pos;
        while self.toks[k].tok == Tok::Hash {
            let mut depth = 0;
            loop {
                k += 1;
                match self.toks.get(k).map(|t| &t.tok) {
                    Some(Tok::LBracket) => depth += 1,
                    Some(Tok::RBracket) if depth > 1 => depth -= 1,
                    Some(Tok::RBracket) => break,
                    Some(_) if depth > 0 => {}
                    _ => return false,
                }
            }
            k += 1;
        }
        self.toks.get(k).is_some_and(|t| t.tok == Tok::LIdent("grammar".into()))
    }

    /// A spec, or if `part` is set perhaps only a part of one
    fn spec(&mut self, part: bool) -> PResult<Spec> {
        let mut decls = Vec::new();
        if part && !self.at_grammar() {
            self.decls(&mut decls);
            return Ok(Spec { name: Spanned::new(String::new(), Span::default()), decls, order: vec![] });
        }
        // Attributes of the whole grammar: `#[glr]`, `#[expect(2)]`, `#[repair]`
        for a in self.attrs()? {
            match a {
                Attr::Glr(sp) => decls.push(Decl::Glr(sp)),
                Attr::Expect(n, sp) => decls.push(Decl::Expect(n, sp)),
                Attr::Repair(sp) => decls.push(Decl::Repair(sp)),
                a => self.misplaced(&a),
            }
        }
        if !self.at_word("grammar") {
            return self.err("`grammar <Name>` at the beginning of the file");
        }
        self.bump();
        let name = self.uident("a grammar name (capitalized identifier)")?;
        self.decls(&mut decls);
        Ok(Spec { name, decls, order: vec![] })
    }

    fn decls(&mut self, decls: &mut Vec<Decl>) {
        while self.toks[self.pos].tok != Tok::Eof {
            let start = self.pos;
            // After an error in one
            (self.in_group, self.in_token) = (false, false);
            (self.in_arm, self.unplaced, self.edge, self.anchor) = (false, 0, DECL, start);
            self.brackets.clear();
            if !self.at_decl_start() {
                let d = Diagnostic::error(self.span(), format!("unexpected {}: the declaration above ends before it", self.found()));
                self.diags.push(d.note("a declaration starts at the beginning of a line, and the lines that go on with it are indented"));
                self.recover(start);
                continue;
            }
            match self.decl() {
                Ok(d) => decls.push(d),
                Err(Reported) => self.recover(start),
            }
            decls.append(&mut self.extra);
        }
    }

    fn misplaced(&mut self, a: &Attr) {
        let msg = format!("{} applies only to {}", a.show(), a.place());
        self.diags.error(a.span(), msg);
    }

    fn decl(&mut self) -> PResult<Decl> {
        if self.at(&Tok::Hash) {
            // The declaration after them starts a line too
            self.edge = FILE;
            let attrs = self.attrs()?;
            (self.edge, self.anchor) = (DECL, self.pos);
            let is_rule = self.at_word("rule");
            if self.at_word("token") || self.at_word("skip") {
                return self.lexical_decl(attrs);
            }
            if self.at_word("inside") {
                let anns = self.annotations(attrs);
                let mut d = self.inside_decl()?;
                if let Decl::Inside(x) = &mut d {
                    x.annotations = anns;
                }
                return Ok(d);
            }
            if self.at_word("test") {
                let mut features = Vec::new();
                let lo = attrs.first().map(|a| a.span());
                for a in attrs {
                    match a {
                        Attr::Features(fs, _) => features.extend(fs),
                        a => self.misplaced(&a),
                    }
                }
                let mut d = self.test_decl()?;
                if let Decl::Test(t) = &mut d {
                    t.features = features;
                    if let Some(lo) = lo {
                        t.span = lo.to(t.span);
                    }
                }
                return Ok(d);
            }
            if self.at_word("feature") {
                let mut default: Option<Name> = None;
                for a in attrs {
                    match a {
                        Attr::Default(_, sp) if default.is_some() => self.diags.error(sp, "a feature has one default value"),
                        Attr::Default(v, _) => default = Some(v),
                        a => self.misplaced(&a),
                    }
                }
                let mut d = self.feature_decl()?;
                if let Decl::Feature(f) = &mut d {
                    f.default = default;
                }
                return Ok(d);
            }
            if !is_rule {
                if let Some(a) = attrs.iter().find(|a| matches!(a, Attr::Glr(_) | Attr::Expect(..) | Attr::Repair(_))) {
                    self.misplaced(a);
                } else {
                    let sp = attrs.last().map_or(self.span(), |a| a.span());
                    self.diags.error(sp, "attributes apply only to the grammar, rules, alternatives, tokens, skips, lexical contexts and features");
                }
                return Err(Reported);
            }
            let mut anns = Vec::new();
            let mut inline = false;
            let mut missing = Vec::new();
            for a in attrs {
                match a {
                    Attr::Ann(a) => anns.push(a),
                    Attr::Inline(_) => inline = true,
                    Attr::Missing(e, sp) => missing.push((e, sp)),
                    a => self.misplaced(&a),
                }
            }
            let mut d = self.rule_decl(inline)?;
            if let Decl::Rule(r) = &mut d {
                r.annotations = anns;
                let target = Symbol { kind: SymbolKind::Nonterminal(r.name.node.clone()), span: r.name.span };
                self.extra.extend(missing.into_iter().map(|(e, sp)| Decl::Missing(target.clone(), e, sp)));
            }
            return Ok(d);
        }
        if self.at_word("precedence") {
            return self.precedence_decl();
        }
        if self.at_word("test") {
            return self.test_decl();
        }
        if self.at_word("fn") {
            return self.fun_decl();
        }
        if self.at_word("diagnostic") {
            return self.diagnostic_decl();
        }
        // Nothing else can start with these names here, so mistakes after them are explained
        if matches!(self.peek(), Tok::LIdent(s) if s == "import") {
            self.bump();
            let Tok::Str(path) = self.peek().clone() else {
                return self.err("the name of a file, as in `import \"tokens.polypact\"`");
            };
            return Ok(Decl::Import(Spanned::new(path, self.bump().span)));
        }
        if matches!(self.peek(), Tok::LIdent(s) if s == "effect") {
            return self.effect_decl();
        }
        if matches!(self.peek(), Tok::LIdent(s) if s == "handler") {
            return self.handler_decl();
        }
        if self.at_word("locale") {
            return self.locale_decl();
        }
        match self.peek().clone() {
            Tok::LIdent(s) if s == "type" => self.type_decl(),
            Tok::LIdent(s) if s == "token" || s == "skip" => self.lexical_decl(vec![]),
            Tok::LIdent(s) if s == "inside" => self.inside_decl(),
            Tok::LIdent(s) if s == "start" => {
                self.bump();
                let mut names = vec![self.lident("a rule name")?];
                while matches!(self.peek(), Tok::LIdent(_)) {
                    names.push(self.lident("a rule name")?);
                }
                Ok(Decl::Start(names))
            }
            Tok::LIdent(s) if s == "extern" => self.extern_decl(),
            Tok::LIdent(s) if s == "feature" => self.feature_decl(),
            Tok::LIdent(s) if s == "rule" => self.rule_decl(false),
            Tok::LIdent(s) if s == "grammar" => {
                let sp = self.span();
                self.diags.error(sp, "`grammar` may appear only once, at the beginning of the file");
                Err(Reported)
            }
            Tok::Directive(d) => {
                let sp = self.span();
                let hint = match d.as_str() {
                    "left" | "right" | "nonassoc" => "precedences are declared as `precedence = left \"+\" \"-\"  right UMINUS`",
                    "prec" => "write `#[prec(...)]` after the `|` of the alternative",
                    "inline" => "write `#[inline]` before `rule`",
                    "glr" => "write `#[glr]` before `grammar`",
                    "expect" => "write `#[expect(N)]` before `grammar`",
                    "repair" => "write `#[repair]` before `grammar`",
                    "missing" => "write `#[missing = value]` before the token or rule",
                    _ => "",
                };
                let mut diag = Diagnostic::error(sp, format!("unknown directive `%{}`", d));
                if !hint.is_empty() {
                    diag = diag.note(hint);
                }
                self.diags.push(diag);
                Err(Reported)
            }
            _ => self.err("a declaration (`type`, `token`, `skip`, `inside`, `rule`, `start`, `extern`, `fn`, `effect`, `handler`, `precedence`, ...)"),
        }
    }

    /// `type T = | C1 | C2(A, B) | C3 { f: A }` or `type T = { f: A, g: B }` (record).
    fn type_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // type
        let name = self.uident("a type name (capitalized identifier)")?;
        if self.at(&Tok::LBrace) {
            let sp = self.span();
            self.diags.error(sp, format!("expected `=`: a record type is declared as `type {} = {{ field: T, ... }}`", name.node));
            return Err(Reported);
        }
        self.expect(&Tok::Eq, "`=`")?;
        if self.at(&Tok::LBrace) {
            let fields = self.record_fields()?;
            let span = kw.to(self.prev_span());
            let ctor = CtorDef { name: name.clone(), args: CtorArgs::Record(fields), span };
            return Ok(Decl::Data(TypeDef { name, ctors: vec![ctor], record: true, span }));
        }
        let ctors = self.bars(false, Self::ctor_def)?;
        let span = kw.to(self.prev_span());
        Ok(Decl::Data(TypeDef { name, ctors, record: false, span }))
    }

    fn ctor_def(&mut self) -> PResult<CtorDef> {
        let name = self.uident("a constructor name (capitalized identifier)")?;
        let args = if self.at(&Tok::LBrace) {
            CtorArgs::Record(self.record_fields()?)
        } else if self.eat(&Tok::LParen) {
            let mut tys = Vec::new();
            while !self.at(&Tok::RParen) {
                tys.push(self.type_expr()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(&Tok::RParen, "`,` or `)`")?;
            if tys.is_empty() {
                let sp = name.span.to(self.prev_span());
                self.diags.error(sp, format!("a constructor without arguments is written just `{}`", name.node));
                return Err(Reported);
            }
            CtorArgs::Tuple(tys)
        } else {
            match self.peek() {
                Tok::UIdent(_) | Tok::LIdent(_) | Tok::LBracket => {
                    let sp = self.span();
                    self.diags.error(sp, format!("constructor arguments are written in parentheses, e.g. `{}(int, string)`", name.node));
                    return Err(Reported);
                }
                _ => CtorArgs::None,
            }
        };
        let span = name.span.to(self.prev_span());
        Ok(CtorDef { name, args, span })
    }

    /// `{ f: T, g: U }`
    fn record_fields(&mut self) -> PResult<Vec<FieldDef>> {
        self.expect(&Tok::LBrace, "`{`")?;
        let mut fields = Vec::new();
        while !self.at(&Tok::RBrace) {
            let name = self.lident("a field name")?;
            self.expect(&Tok::Colon, "`:` and the field type")?;
            let ty = self.type_expr()?;
            fields.push(FieldDef { name, ty });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RBrace, "`,` or `}`")?;
        Ok(fields)
    }

    /// A type: `int`, `Expr`, `List<Expr>`, `Option<T>`, `(int, string)`, `()`.
    fn type_expr(&mut self) -> PResult<TypeExpr> {
        self.nested(Self::type_expr_inner)
    }

    fn type_expr_inner(&mut self) -> PResult<TypeExpr> {
        let lo = self.span();
        match self.peek().clone() {
            Tok::UIdent(s) | Tok::LIdent(s) => {
                self.bump();
                if !self.eat(&Tok::Lt) {
                    return Ok(TypeExpr { kind: TypeExprKind::Name(s), span: lo });
                }
                let mut args = vec![self.type_expr()?];
                while self.eat(&Tok::Comma) {
                    args.push(self.type_expr()?);
                }
                let hi = self.expect(&Tok::Gt, "`,` or `>`")?;
                Ok(TypeExpr { kind: TypeExprKind::App(Spanned::new(s, lo), args), span: lo.to(hi) })
            }
            Tok::LParen => {
                self.bump();
                let mut tys = Vec::new();
                while !self.at(&Tok::RParen) {
                    tys.push(self.type_expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
                if tys.len() == 1 {
                    let mut t = tys.pop().unwrap();
                    t.span = lo.to(hi);
                    return Ok(t);
                }
                Ok(TypeExpr { kind: TypeExprKind::Tuple(tys), span: lo.to(hi) })
            }
            Tok::LBracket => {
                self.diags.error(lo, "list types are written `List<T>`");
                Err(Reported)
            }
            _ => self.err("a type"),
        }
    }

    /// The attributes that stay annotations; the others are out of place
    fn annotations(&mut self, attrs: Vec<Attr>) -> Vec<Annotation> {
        let mut out = Vec::new();
        for a in attrs {
            match a {
                Attr::Ann(a) => out.push(a),
                a => self.misplaced(&a),
            }
        }
        out
    }

    /// `token` or `skip`, after its attributes
    fn lexical_decl(&mut self, attrs: Vec<Attr>) -> PResult<Decl> {
        if self.at_word("skip") {
            let annotations = self.annotations(attrs);
            let kw = self.bump().span;
            let name = if let Tok::UIdent(_) = self.peek() {
                let name = self.uident("a name")?;
                self.expect(&Tok::Eq, "`=` and a regex after the name of what is skipped, as in `skip COMMENT = /#.*/`")?;
                Some(name)
            } else {
                None
            };
            let Tok::Regex(r) = self.peek().clone() else {
                return self.err(if name.is_some() { "a regex `/.../`" } else { "a regex `/.../` after `skip`" });
            };
            let re = Spanned::new(r, self.bump().span);
            return Ok(Decl::Skip(SkipDecl { annotations, name, span: kw.to(re.span), re }));
        }
        let mut anns = Vec::new();
        let mut missing = Vec::new();
        for a in attrs {
            match a {
                Attr::Ann(a) => anns.push(a),
                Attr::Missing(e, sp) => missing.push((e, sp)),
                a => self.misplaced(&a),
            }
        }
        let mut d = self.token_decl()?;
        let Decl::Tokens(ts) = &mut d else { unreachable!() };
        for t in ts.iter_mut() {
            t.annotations = anns.clone();
        }
        let target = match &ts[..] {
            [t] => Some(match (&t.name, &t.literal) {
                (Some(n), _) => Symbol { kind: SymbolKind::Terminal(n.node.clone()), span: n.span },
                (None, Some(l)) => Symbol { kind: SymbolKind::Literal(l.node.clone()), span: l.span },
                (None, None) => unreachable!("a token has a name or a literal"),
            }),
            _ => None,
        };
        for (e, sp) in missing {
            match &target {
                Some(t) => self.extra.push(Decl::Missing(t.clone(), e, sp)),
                None => self.diags.error(sp, "`#[missing = ...]` applies to a `token` line that declares one token"),
            }
        }
        Ok(d)
    }

    /// `inside template =`, and below it, indented, the tokens and skips of the context
    fn inside_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span;
        let name = self.lident("the name of a lexical context (lowercase identifier)")?;
        self.expect(&Tok::Eq, "`=`, and below it the tokens of the context, indented")?;
        const LINES: &str = "`token` or `skip` on a line of its own, indented, for each token of the context";
        let col = self.toks[self.pos].col;
        if !self.toks[self.pos].first || matches!(self.peek(), Tok::Eof | Tok::Outdent) {
            return self.err(LINES);
        }
        let mut decls = Vec::new();
        loop {
            // Up to a line that is not indented
            (self.edge, self.anchor) = (DECL, usize::MAX);
            if matches!(self.peek(), Tok::Eof | Tok::Outdent) {
                break;
            }
            self.line_at(col, LINES)?;
            self.edge = Edge { col: col as i64 - 1, block: false };
            let attrs = self.attrs()?;
            self.line_at(col, LINES)?;
            (self.edge, self.anchor) = (Edge { col: col as i64, block: false }, self.pos);
            if !self.at_word("token") && !self.at_word("skip") {
                if let Tok::LIdent(_) = self.peek() {
                    let d = Diagnostic::error(self.span(), "a lexical context has only `token` and `skip` declarations");
                    self.diags.push(d.note("everything else is declared outside of it, at the beginning of a line"));
                    return Err(Reported);
                }
                return self.err(LINES);
            }
            decls.push(self.lexical_decl(attrs)?);
        }
        Ok(Decl::Inside(InsideDecl { annotations: vec![], name, decls, span: kw.to(self.prev_span()) }))
    }

    /// Checks that the token at the cursor, if it starts a line, is at this column
    fn line_at(&mut self, col: u32, what: &str) -> PResult<()> {
        let t = &self.toks[self.pos];
        if t.first && t.col != col || !t.first && self.toks[self.pos - 1].tok != Tok::RBracket {
            let d = Diagnostic::error(self.span(), format!("expected {}, found {}", what, self.found()));
            self.diags.push(d.note("the declarations of a context stand below each other"));
            return Err(Reported);
        }
        Ok(())
    }

    fn token_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span;
        let mut items = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::Str(s) => {
                    let sp = self.bump().span;
                    items.push(TokenDecl {
                        annotations: vec![],
                        name: None,
                        literal: Some(Spanned::new(s.clone(), sp)),
                        ty: None,
                        pattern: Some(Spanned::new(PatternSrc::Literal(s.clone()), sp)),
                        others: vec![],
                        convert: None,
                        span: sp,
                    });
                    if matches!(self.peek(), Tok::Eq | Tok::Bar) {
                        let d = Diagnostic::error(self.span(), format!("only a token with a name can have a pattern or other spellings, and {:?} has none", s));
                        self.diags.push(d.note(format!("give it one: `token NAME = {:?} | /.../`", s)));
                        return Err(Reported);
                    }
                }
                Tok::UIdent(s) => {
                    let sp = self.bump().span;
                    let name = Spanned::new(s, sp);
                    // The value type is written like a constructor argument: `NUM(int)`
                    let ty = if self.eat(&Tok::LParen) {
                        if self.at(&Tok::RParen) {
                            let sp = name.span.to(self.span());
                            self.diags.error(sp, format!("a token without a value is written just `{}`", name.node));
                            return Err(Reported);
                        }
                        let ty = self.type_expr()?;
                        if self.at(&Tok::Comma) {
                            let sp = self.span();
                            self.diags.error(
                                sp,
                                format!("a token carries one value; use a tuple type, e.g. `{}((int, string))`", name.node),
                            );
                            return Err(Reported);
                        }
                        self.expect(&Tok::RParen, "`)` after the token type")?;
                        Some(ty)
                    } else {
                        None
                    };
                    if self.at(&Tok::Colon) {
                        let sp = self.span();
                        self.diags.error(sp, format!("the token type is written in parentheses, e.g. `token {}(string) = /.../`", name.node));
                        return Err(Reported);
                    }
                    if let Tok::Str(l) = self.peek().clone() {
                        let d = Diagnostic::error(self.span(), "expected `=` between the name of a token and its text");
                        self.diags.push(d.note(format!("write `token {} = {:?}`; if they are two tokens, declare each with its own `token`", name.node, l)));
                        return Err(Reported);
                    }
                    let (mut literal, mut pattern, mut others, mut convert) = (None, None, vec![], None);
                    if self.eat(&Tok::Eq) {
                        match self.peek().clone() {
                            Tok::Regex(r) => {
                                let rsp = self.bump().span;
                                pattern = Some(Spanned::new(PatternSrc::Regex(r), rsp));
                                if self.at(&Tok::Bar) {
                                    let d = Diagnostic::error(self.span(), "only a literal can have other spellings after it");
                                    self.diags.push(d.note("write the literal first, `token NAME = \"if\" | /.../`, or put the `|` into the regex"));
                                    return Err(Reported);
                                }
                            }
                            Tok::Str(l) => {
                                let lsp = self.bump().span;
                                literal = Some(Spanned::new(l.clone(), lsp));
                                pattern = Some(Spanned::new(PatternSrc::Literal(l), lsp));
                                others = self.other_spellings()?;
                            }
                            _ => return self.err("a regex `/.../` or a string literal"),
                        }
                        if let Tok::FatArrow | Tok::LBrace = self.peek() {
                            let d = Diagnostic::error(self.span(), "the value of a token is written after `->`");
                            self.diags.push(d.note("e.g. `token HEX(int) = /0x[0-9a-f]+/ -> hex($text)`"));
                            return Err(Reported);
                        }
                        if self.eat(&Tok::Arrow) {
                            self.in_token = true;
                            let e = self.body();
                            self.in_token = false;
                            convert = Some(e?);
                        }
                        let next = matches!(self.peek(), Tok::UIdent(_) | Tok::Str(_));
                        if next || !items.is_empty() {
                            let sp = if next { self.span() } else { sp };
                            let d = Diagnostic::error(sp, "a token with `=` has a declaration of its own");
                            self.diags.push(d.note("one `token` can declare several literals or names, `token \"+\" \"-\"`, but only one `token NAME = ...`"));
                            return Err(Reported);
                        }
                    }
                    let span = sp.to(self.prev_span());
                    items.push(TokenDecl { annotations: vec![], name: Some(name), literal, ty, pattern, others, convert, span });
                }
                _ => break,
            }
        }
        if items.is_empty() {
            self.diags.error(kw, "`token` must be followed by at least one token name or literal");
            return Err(Reported);
        }
        Ok(Decl::Tokens(items))
    }

    /// After a token's literal: `| "<:" | /re/`, other texts that are the same token
    fn other_spellings(&mut self) -> PResult<Vec<Spanned<PatternSrc>>> {
        let mut out = Vec::new();
        while self.eat(&Tok::Bar) {
            let p = match self.peek().clone() {
                Tok::Regex(r) => PatternSrc::Regex(r),
                Tok::Str(l) => PatternSrc::Literal(l),
                _ => return self.err("another spelling of the token, a regex `/.../` or a string literal"),
            };
            out.push(Spanned::new(p, self.bump().span));
        }
        Ok(out)
    }

    /// `extern f(string, int) -> T`
    fn extern_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span;
        let name = self.lident("a function name")?;
        self.expect(&Tok::LParen, "`(` and the parameter types, e.g. `extern f(string) -> int`")?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            params.push(self.type_expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`,` or `)`")?;
        if params.is_empty() {
            let sp = kw.to(self.prev_span());
            self.diags.error(sp, "an extern function needs at least one parameter");
            return Err(Reported);
        }
        self.expect(&Tok::Arrow, "`->` and the result type")?;
        let ret = self.type_expr()?;
        Ok(Decl::Extern(ExternDecl { name, params, ret, span: kw.to(self.prev_span()) }))
    }

    /// `fn name(x: T, y: U) -> R = body`
    fn fun_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // fn
        // A capitalized name is reported by elaboration (it may be a constructor's)
        let name = match self.peek().clone() {
            Tok::UIdent(s) => Spanned::new(s, self.bump().span),
            _ => self.lident("a function name")?,
        };
        self.expect(&Tok::LParen, "`(` and the parameters, e.g. `fn f(x: int) -> int = x`")?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            let p = self.lident("a parameter name")?;
            if !self.eat(&Tok::Colon) {
                let sp = self.span();
                self.diags.push(
                    Diagnostic::error(sp, format!("expected `:` and the type of parameter `{}`, found {}", p.node, self.found()))
                        .note("the parameters of a function need types, e.g. `fn f(x: int) -> int = x`"),
                );
                return Err(Reported);
            }
            let t = self.type_expr()?;
            params.push((p, t));
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`,` or `)`")?;
        if !self.eat(&Tok::Arrow) {
            let sp = self.span();
            self.diags.push(
                Diagnostic::error(sp, format!("expected `->` and the result type of `{}`, found {}", name.node, self.found()))
                    .note("a function needs its result type, e.g. `fn f(x: int) -> int = x`"),
            );
            return Err(Reported);
        }
        let ret = self.type_expr()?;
        self.expect(&Tok::Eq, "`=` and the function's body")?;
        let body = self.body()?;
        let span = kw.to(self.prev_span());
        Ok(Decl::Fun(FunDecl { name, params, ret, body, span }))
    }

    /// `diagnostic(PC0101) Name(T, ...)`, also `Name { f: T, ... }` or `Name`; the code is
    /// optional
    fn diagnostic_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // diagnostic
        let mut code = None;
        if self.eat(&Tok::LParen) {
            code = Some(match self.peek().clone() {
                Tok::UIdent(s) | Tok::LIdent(s) => Spanned::new(s, self.bump().span),
                Tok::Int(_) => {
                    let sp = self.span();
                    self.diags.push(
                        Diagnostic::error(sp, "a diagnostic code starts with letters").note("a code is letters followed by digits, as in `PC0101`"),
                    );
                    return Err(Reported);
                }
                _ => return self.err("a diagnostic code, as in `diagnostic(PC0101) BreakOutside`"),
            });
            self.expect(&Tok::RParen, "`)` after the diagnostic code")?;
        }
        let ctor = self.ctor_def()?;
        let span = kw.to(self.prev_span());
        Ok(Decl::Diagnostic(DiagnosticDecl { code, ctor, span }))
    }

    /// `locale ja = | "message" -> "translation" | ...`
    fn locale_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // locale
        let name = match self.peek().clone() {
            Tok::Str(s) | Tok::UIdent(s) => Spanned::new(s, self.bump().span),
            _ => self.lident("the name of a language, as in `locale ja =`")?,
        };
        self.expect(&Tok::Eq, "`=` and the messages, e.g. `locale ja = | \"unexpected {0}\" -> \"...\"`")?;
        let entries = self.bars(false, |p| {
            let key = p.message("a message in English, as a string")?;
            p.expect(&Tok::Arrow, "`->` and its translation")?;
            Ok(LocaleEntry { key, text: p.message("the translation, as a string")? })
        })?;
        Ok(Decl::Locale(LocaleDecl { name, entries, span: kw.to(self.prev_span()) }))
    }

    fn message(&mut self, what: &str) -> PResult<Spanned<String>> {
        match self.peek().clone() {
            Tok::Str(s) => Ok(Spanned::new(s, self.bump().span)),
            _ => self.err(what),
        }
    }

    /// `effect E = | op(T, ...) -> R | ...`
    fn effect_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // effect
        let name = self.uident("an effect name (capitalized identifier)")?;
        self.expect(&Tok::Eq, "`=` and the operations, e.g. `effect Scope = | declare(string) -> ()`")?;
        let ops = self.bars(false, Self::operation)?;
        Ok(Decl::Effect(EffectDecl { name, ops, span: kw.to(self.prev_span()) }))
    }

    /// `op(T, ...) -> R`
    fn operation(&mut self) -> PResult<OpDecl> {
        let op = self.lident("an operation name (lowercase identifier)")?;
        self.expect(&Tok::LParen, "`(` and the parameter types, e.g. `declare(string) -> ()`")?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            if matches!((self.peek(), self.peek_at(1)), (Tok::LIdent(_), Tok::Colon)) {
                let sp = self.span();
                self.diags.push(
                    Diagnostic::error(sp, "the parameters of an operation have types only, not names")
                        .note("e.g. `declare(string, bool) -> ()`; the handler's clause names them"),
                );
                return Err(Reported);
            }
            params.push(self.type_expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`,` or `)`")?;
        self.expect(&Tok::Arrow, "`->` and the operation's result type (`()` if it has none)")?;
        let ret = self.type_expr()?;
        let span = op.span.to(self.prev_span());
        Ok(OpDecl { name: op, params, ret, span })
    }

    /// `handler H(x: T = e) : E = | op(a, ...) -> x := e; r | ...`
    fn handler_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // handler
        let name = self.uident("a handler name (capitalized identifier)")?;
        if self.at(&Tok::Colon) {
            let d = Diagnostic::error(self.span(), "expected the handler's state in parentheses");
            self.diags.push(d.note(format!("e.g. `handler {}(x: int = 0) : E = | op(a) -> x := a`: the state's name, type and initial value, and the effect", name.node)));
            return Err(Reported);
        }
        self.expect(&Tok::LParen, "`(` and the handler's state, e.g. `handler Counter(n: int = 0) : Count = ...`")?;
        let sname = self.lident("the name of the state")?;
        self.expect(&Tok::Colon, "`:` and the type of the state")?;
        let ty = self.type_expr()?;
        self.expect(&Tok::Eq, "`=` and the initial state")?;
        let init = self.delimited_expr()?;
        if self.eat(&Tok::Comma) && !self.at(&Tok::RParen) {
            let sp = self.span();
            self.diags.push(Diagnostic::error(sp, "a handler has one state").note("use a tuple or a record to keep several values"));
            return Err(Reported);
        }
        self.expect(&Tok::RParen, "`)` after the initial state")?;
        self.expect(&Tok::Colon, "`:` and the effect it handles, e.g. `handler Counter(n: int = 0) : Count = ...`")?;
        let effect = self.uident("the name of an effect")?;
        self.expect(&Tok::Eq, "`=` and a clause for each operation, e.g. `= | op(a) -> result`")?;
        if !self.at(&Tok::Bar) {
            return self.err("`|` and a clause for each operation, e.g. `| op(a) -> result`");
        }
        let clauses = self.bars(false, Self::clause)?;
        Ok(Decl::Handler(HandlerDecl { name, effect, state: (sname, ty, init), clauses, span: kw.to(self.prev_span()) }))
    }

    /// `op(a, ...) -> x := e; r`
    fn clause(&mut self) -> PResult<ClauseDecl> {
        let op = self.lident("the operation a clause is for")?;
        self.expect(&Tok::LParen, "`(` and the names of the operation's arguments")?;
        let mut params = Vec::new();
        while !self.at(&Tok::RParen) {
            if self.at(&Tok::Underscore) {
                params.push(Spanned::new("_".to_string(), self.bump().span));
            } else {
                params.push(self.lident("the name of an argument, or `_`")?);
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "`,` or `)`")?;
        self.expect(&Tok::Arrow, "`->` and the operation's result, after any `state := e;`")?;
        let body = self.arm_body()?;
        let span = op.span.to(self.prev_span());
        Ok(ClauseDecl { op, params, body, span })
    }

    /// `precedence { left "+" "-"  left "*" "/"  right UMINUS }`: loosest first
    /// `precedence =` or `precedence name =` and the levels, on one line or below each other
    fn precedence_decl(&mut self) -> PResult<Decl> {
        let lo = self.bump().span; // precedence
        let name = if matches!(self.peek(), Tok::LIdent(_)) { Some(self.lident("a name")?) } else { None };
        if !self.eat(&Tok::Eq) {
            let d = Diagnostic::error(self.span(), format!("expected `=`, found {}", self.found()));
            self.diags.push(d.note("write `precedence =` and the levels, as in `left \"+\" \"-\"`, each on a line of its own"));
            return Err(Reported);
        }
        let mut levels: Vec<PrecLevel> = Vec::new();
        let mut col = None;
        while !self.at_decl_start() {
            let start = &self.toks[self.pos];
            if start.first && *col.get_or_insert(start.col) != start.col {
                let d = Diagnostic::error(start.span, "this line is not below the levels that it goes on with");
                self.diags.push(d.note("the levels stand below each other, and the rest of a long one is indented more"));
                return Err(Reported);
            }
            let start = start.span;
            let assoc = match self.peek() {
                Tok::LIdent(a) if a == "left" => Assoc::Left,
                Tok::LIdent(a) if a == "right" => Assoc::Right,
                Tok::LIdent(a) if a == "nonassoc" => Assoc::Nonassoc,
                _ if levels.is_empty() => return self.err("`left`, `right` or `nonassoc`"),
                _ => return self.err("a token or another level (`left`, `right` or `nonassoc`)"),
            };
            self.bump();
            let mut syms = Vec::new();
            // The rest of the level: on its line, or indented more
            while !(self.toks[self.pos].first && col.is_none_or(|c| self.toks[self.pos].col <= c)) {
                let sp = self.span();
                syms.push(match self.peek().clone() {
                    Tok::UIdent(s) => SymRef::Name(Spanned::new(s, sp)),
                    Tok::Str(s) => SymRef::Literal(Spanned::new(s, sp)),
                    _ => break,
                });
                self.bump();
            }
            if syms.is_empty() {
                return self.err("a token name or literal");
            }
            levels.push(PrecLevel { assoc, syms, span: start.to(self.prev_span()) });
        }
        if levels.is_empty() {
            return self.err("`left`, `right` or `nonassoc`");
        }
        Ok(Decl::Prec(name, levels, lo.to(self.prev_span())))
    }

    /// Attributes: `#[name = "an expression"]`, `#[when(gnu)]`, `#[inline]`, `#[prec(UMINUS)]`, ...
    fn attrs(&mut self) -> PResult<Vec<Attr>> {
        let mut out = Vec::new();
        while self.at(&Tok::Hash) {
            let lo = self.bump().span; // #
            self.expect(&Tok::LBracket, "`[` after `#`, as in `#[name = \"an expression\"]`")?;
            let name = self.lident("an attribute name, e.g. `#[name = \"an expression\"]`")?;
            let attr = match name.node.as_str() {
                "inline" | "glr" | "repair" => {
                    let sp = lo.to(self.expect(&Tok::RBracket, "`]`")?);
                    match name.node.as_str() {
                        "inline" => Attr::Inline(sp),
                        "glr" => Attr::Glr(sp),
                        _ => Attr::Repair(sp),
                    }
                }
                "prec" => {
                    self.expect(&Tok::LParen, "`(` and a token, as in `#[prec(UMINUS)]`")?;
                    let sym = match self.peek().clone() {
                        Tok::UIdent(s) => {
                            let sp = self.bump().span;
                            SymRef::Name(Spanned::new(s, sp))
                        }
                        Tok::Str(s) => {
                            let sp = self.bump().span;
                            SymRef::Literal(Spanned::new(s, sp))
                        }
                        _ => return self.err("a token or precedence name, as in `#[prec(UMINUS)]`"),
                    };
                    self.expect(&Tok::RParen, "`)`")?;
                    Attr::Prec(sym, lo.to(self.expect(&Tok::RBracket, "`]`")?))
                }
                "expect" => {
                    self.expect(&Tok::LParen, "`(` and the number of conflicts, as in `#[expect(2)]`")?;
                    let n = match self.peek().clone() {
                        Tok::Int(n) => {
                            self.bump();
                            n
                        }
                        _ => return self.err("the number of conflicts, as in `#[expect(2)]`"),
                    };
                    self.expect(&Tok::RParen, "`)`")?;
                    Attr::Expect(n, lo.to(self.expect(&Tok::RBracket, "`]`")?))
                }
                "check" => {
                    self.expect(&Tok::LParen, "`(` and a function, as in `#[check(check_program)]`")?;
                    let f = self.lident("a function name")?;
                    self.expect(&Tok::RParen, "`)`")?;
                    let span = lo.to(self.expect(&Tok::RBracket, "`]`")?);
                    Attr::Ann(Annotation { name, args: vec![f], cond: None, span })
                }
                "enter" => {
                    self.expect(&Tok::LParen, "`(` and a lexical context, as in `#[enter(template)]`")?;
                    let c = self.lident("the name of a lexical context")?;
                    self.expect(&Tok::RParen, "`)`")?;
                    let span = lo.to(self.expect(&Tok::RBracket, "`]`")?);
                    Attr::Ann(Annotation { name, args: vec![c], cond: None, span })
                }
                "default" => {
                    self.expect(&Tok::LParen, "`(` and a value of the feature, as in `#[default(c17)]`")?;
                    let v = self.lident("a value of the feature")?;
                    self.expect(&Tok::RParen, "`)`")?;
                    Attr::Default(v, lo.to(self.expect(&Tok::RBracket, "`]`")?))
                }
                "features" => {
                    self.expect(&Tok::LParen, "`(` and feature settings, as in `#[features(gnu, std = c11)]`")?;
                    let mut fs = Vec::new();
                    loop {
                        let f = self.lident("a feature name")?;
                        let v = if self.eat(&Tok::Eq) { Some(self.lident("a value of the feature")?) } else { None };
                        fs.push((f, v));
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    self.expect(&Tok::RParen, "`,` or `)`")?;
                    Attr::Features(fs, lo.to(self.expect(&Tok::RBracket, "`]`")?))
                }
                "missing" => {
                    self.expect(&Tok::Eq, "`=` and a value, as in `#[missing = \"_\"]`")?;
                    let e = self.expr()?;
                    Attr::Missing(e, lo.to(self.expect(&Tok::RBracket, "`]` after the value")?))
                }
                _ => {
                    let mut args = Vec::new();
                    let mut cond = None;
                    if self.eat(&Tok::LParen) {
                        cond = Some(self.cond()?);
                        self.expect(&Tok::RParen, "`&&`, `||` or `)`")?;
                    } else if self.eat(&Tok::Eq) {
                        match self.peek().clone() {
                            Tok::Str(s) => {
                                let sp = self.bump().span;
                                args.push(Spanned::new(s, sp));
                            }
                            _ => return self.err("a string literal"),
                        }
                    }
                    self.expect(&Tok::RBracket, "`= \"...\"` or `]`")?;
                    Attr::Ann(Annotation { name, args, cond, span: lo.to(self.prev_span()) })
                }
            };
            out.push(attr);
        }
        Ok(out)
    }

    /// `test rule "input" = expr` or `test rule "input" fails ["text"]`
    fn test_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // test
        let rule = self.lident("a rule name")?;
        let input = match self.peek().clone() {
            Tok::Str(s) => Spanned::new(s, self.bump().span),
            _ => return self.err("the input as a string literal"),
        };
        let expect = if self.eat(&Tok::Eq) {
            TestExpect::Value(self.body()?)
        } else if matches!(self.peek(), Tok::LIdent(s) if s == "fails") {
            self.bump();
            match self.peek().clone() {
                Tok::Str(s) => Some(Spanned::new(s, self.bump().span)),
                _ => None,
            }
            .map_or(TestExpect::Fails(None), |m| TestExpect::Fails(Some(m)))
        } else {
            return self.err("`= value` or `fails` after the input of a test");
        };
        Ok(Decl::Test(TestDecl { features: vec![], rule, input, expect, span: kw.to(self.prev_span()) }))
    }

    /// `feature gnu` or `feature std = | c11 | c17 | c23`
    fn feature_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // feature
        let name = self.lident("a feature name (lowercase identifier)")?;
        let mut values = Vec::new();
        if self.eat(&Tok::Eq) {
            values = self.bars(false, |p| p.lident("a value name (lowercase identifier)"))?;
        }
        Ok(Decl::Feature(FeatureDecl { name, values, default: None, span: kw.to(self.prev_span()) }))
    }

    /// `gnu`, `std >= c17`, `a && b`, `a || b`, `!a`, `(a)`; as in Pact, `&&` binds tighter than `||`
    fn cond(&mut self) -> PResult<Cond> {
        self.nested(|p| {
            let mut xs = vec![p.cond_and()?];
            while p.eat(&Tok::OrOr) {
                xs.push(p.cond_and()?);
            }
            Ok(if xs.len() == 1 { xs.pop().unwrap() } else { Cond::Any(xs) })
        })
    }

    fn cond_and(&mut self) -> PResult<Cond> {
        let mut xs = vec![self.cond_operand()?];
        while self.eat(&Tok::AndAnd) {
            xs.push(self.cond_operand()?);
        }
        Ok(if xs.len() == 1 { xs.pop().unwrap() } else { Cond::All(xs) })
    }

    fn cond_operand(&mut self) -> PResult<Cond> {
        if self.eat(&Tok::Bang) {
            return Ok(Cond::Not(Box::new(self.nested(Self::cond_operand)?)));
        }
        if self.eat(&Tok::LParen) {
            let c = self.cond()?;
            self.expect(&Tok::RParen, "`&&`, `||` or `)`")?;
            return Ok(c);
        }
        let name = self.lident("a feature name, `!` or `(`")?;
        if self.at(&Tok::LParen) {
            // How conditions were written before
            let instead = match name.node.as_str() {
                "all" => "a && b",
                "any" => "a || b",
                "not" => "!a",
                _ => return self.err("`&&`, `||` or `)`"),
            };
            self.diags.error(name.span, format!("conditions have no `{}(...)`; write `{}`", name.node, instead));
            return Err(Reported);
        }
        let op = match self.peek() {
            Tok::EqEq => Some(CondOp::Eq),
            Tok::NotEq => Some(CondOp::Ne),
            Tok::Lt => Some(CondOp::Lt),
            Tok::Gt => Some(CondOp::Gt),
            Tok::Eq => {
                let sp = self.span();
                self.diags.error(sp, "write `==` to compare a feature, e.g. `std == c17`");
                return Err(Reported);
            }
            _ => None,
        };
        let Some(mut op) = op else { return Ok(Cond::Feature(name)) };
        self.bump();
        if matches!(op, CondOp::Lt | CondOp::Gt) && self.eat(&Tok::Eq) {
            op = if op == CondOp::Lt { CondOp::Le } else { CondOp::Ge };
        }
        let value = self.lident("a value of the feature")?;
        Ok(Cond::Compare(name, op, value))
    }

    fn rule_decl(&mut self, inline: bool) -> PResult<Decl> {
        let kw = self.bump().span; // rule
        let name = self.lident("a rule name (lowercase identifier)")?;
        let mut params = Vec::new();
        if self.eat(&Tok::LParen) {
            loop {
                match self.peek().clone() {
                    Tok::LIdent(s) | Tok::UIdent(s) => {
                        let sp = self.bump().span;
                        params.push(Spanned::new(s, sp));
                    }
                    _ => return self.err("a parameter name"),
                }
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(&Tok::RParen, "`,` or `)` after a parameter")?;
        }
        if self.at(&Tok::Colon) {
            let sp = self.span();
            self.diags.push(
                Diagnostic::error(sp, "rules have no type annotation")
                    .note("the result type is inferred from the actions; write `rule name = | ...`"),
            );
            return Err(Reported);
        }
        self.expect(&Tok::Eq, "`=`")?;
        let alts = self.bars(false, Self::alt)?;
        Ok(Decl::Rule(RuleDecl { annotations: vec![], name, params, inline, anonymous: false, alts, span: kw.to(self.prev_span()) }))
    }

    fn alt(&mut self) -> PResult<Alt> {
        let lo = self.span();
        let mut annotations = Vec::new();
        let mut prec = None;
        for a in self.attrs()? {
            match a {
                Attr::Ann(a) => annotations.push(a),
                Attr::Prec(p, sp) => {
                    if prec.is_some() {
                        self.diags.error(sp, "an alternative has one `#[prec(...)]`");
                    }
                    prec = Some(p);
                }
                a => self.misplaced(&a),
            }
        }
        let mut items = Vec::new();
        while let Tok::LIdent(_) | Tok::UIdent(_) | Tok::Str(_) | Tok::LParen | Tok::Kw(Kw::Error) = self.peek() {
            items.push(self.item()?);
        }
        if let Tok::Directive(d) = self.peek() {
            if d == "prec" {
                let sp = self.span();
                self.diags.push(
                    Diagnostic::error(sp, "unknown directive `%prec`")
                        .note("write `#[prec(...)]` after the `|` of the alternative"),
                );
                return Err(Reported);
            }
        }
        let ends = match self.peek() {
            Tok::Bar | Tok::Outdent | Tok::Eof => true,
            Tok::RParen => self.in_group,
            _ => false,
        };
        if ends && !items.is_empty() {
            let span = lo.to(self.prev_span());
            return Ok(Alt { annotations, items, prec, action: Expr { kind: ExprKind::Unit, span: Span { lo: span.hi, hi: span.hi } }, implied: true, span });
        }
        if self.at(&Tok::LBrace) {
            let d = Diagnostic::error(self.span(), "the action of an alternative is written after `->`");
            self.diags.push(d.note("e.g. `| a=NUM \"+\" b=NUM -> a + b`"));
            return Err(Reported);
        }
        if !self.at(&Tok::Arrow) {
            return self.err("a grammar symbol or an action `-> ...`");
        }
        self.bump();
        let action = self.arm_body()?;
        Ok(Alt { annotations, items, prec, action, implied: false, span: lo.to(self.prev_span()) })
    }

    fn item(&mut self) -> PResult<Item> {
        let lo = self.span();
        let binder = match (self.peek().clone(), self.peek_at(1)) {
            (Tok::LIdent(s), Tok::Eq) => {
                let sp = self.bump().span;
                self.bump();
                Some(Spanned::new(s, sp))
            }
            _ => None,
        };
        let sym = self.symbol()?;
        let guard = if self.eat(&Tok::Kw(Kw::If)) {
            if self.at(&Tok::Arrow) {
                return self.err("a condition after `if`, as in `n=IDENT if is_typedef(n)`");
            }
            Some(self.guard_expr()?)
        } else {
            None
        };
        Ok(Item { binder, sym, guard, span: lo.to(self.prev_span()) })
    }

    /// The guard of a terminal, which ends at the next symbol, `->` or `|`
    fn guard_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.in_arm, true);
        let r = self.expr();
        self.in_arm = saved;
        r
    }

    fn symbol(&mut self) -> PResult<Symbol> {
        self.nested(|p| {
            let s = p.symbol_inner()?;
            p.suffix(s)
        })
    }

    /// `x?`, `x*`, `x+`: `option(x)`, `list(x)`, `nonempty_list(x)`
    fn suffix(&mut self, s: Symbol) -> PResult<Symbol> {
        let name = |t: &Tok| match t {
            Tok::Question => Some("option"),
            Tok::Star => Some("list"),
            Tok::Plus | Tok::PlusPlus => Some("nonempty_list"),
            _ => None,
        };
        let Some(m) = name(self.peek()) else { return Ok(s) };
        let sp = self.span();
        if sp.lo != s.span.hi {
            let d = Diagnostic::error(sp, format!("a suffix must follow its symbol without a space, as in `item{}`", self.found().trim_matches('`')));
            self.diags.push(d.note("a token is written in quotes: `\"+\"`"));
            return Err(Reported);
        }
        if name(self.peek_at(1)).is_some() || self.at(&Tok::PlusPlus) {
            self.diags.push(Diagnostic::error(sp, "a symbol takes one suffix").note("use parentheses for more: `(item+)?`"));
            return Err(Reported);
        }
        self.bump();
        let span = s.span.to(sp);
        Ok(Symbol { kind: SymbolKind::Apply(Spanned::new(m.into(), sp), vec![s]), span })
    }

    /// `( ... | ... )`: alternatives as in a rule
    fn group(&mut self) -> PResult<Symbol> {
        let lo = self.bump().span;
        let outer = std::mem::replace(&mut self.in_group, true);
        let alts = self.bars(false, Self::alt)?;
        self.in_group = outer;
        let hi = self.expect(&Tok::RParen, "`|` or `)`")?;
        Ok(Symbol { kind: SymbolKind::Group(alts), span: lo.to(hi) })
    }

    fn symbol_inner(&mut self) -> PResult<Symbol> {
        match self.peek().clone() {
            Tok::LParen => self.group(),
            Tok::Kw(Kw::Error) => {
                let sp = self.bump().span;
                Ok(Symbol { kind: SymbolKind::Error, span: sp })
            }
            Tok::Str(s) => {
                let sp = self.bump().span;
                Ok(Symbol { kind: SymbolKind::Literal(s), span: sp })
            }
            Tok::LIdent(s) | Tok::UIdent(s) => {
                let upper = matches!(self.peek(), Tok::UIdent(_));
                let sp = self.bump().span;
                // Treat it as a rule application only when the name and `(` are adjacent
                // (an uppercase name applied is an error, reported by elaboration).
                if self.at(&Tok::LParen) && self.span().lo == sp.hi {
                    self.bump();
                    let mut args = vec![self.symbol()?];
                    while self.eat(&Tok::Comma) {
                        args.push(self.symbol()?);
                    }
                    if self.at(&Tok::Kw(Kw::If)) {
                        let sp = self.span();
                        self.diags.push(
                            Diagnostic::error(sp, "a guard cannot be written inside the arguments of a rule")
                                .note("give the guarded terminal a rule of its own, e.g. `rule type_name = | n=IDENT if is_typedef(n) -> n`"),
                        );
                        return Err(Reported);
                    }
                    let hi = self.expect(&Tok::RParen, "`)`")?;
                    Ok(Symbol { kind: SymbolKind::Apply(Spanned::new(s, sp), args), span: sp.to(hi) })
                } else if upper {
                    Ok(Symbol { kind: SymbolKind::Terminal(s), span: sp })
                } else {
                    Ok(Symbol { kind: SymbolKind::Nonterminal(s), span: sp })
                }
            }
            _ => self.err("a grammar symbol"),
        }
    }

    // ---------- Expressions ----------
    //
    //   expr    := e ; e (right), then binary operators, loosest first (as in C, DESIGN §3.5):
    //                ||  &&  |  ^  &  (left)   == !=  < <= > >=  (non-associative)   ++  (right)
    //                << >>  + -  * / %  (left)
    //   unary   := ('!' | '-' | '~') unary | postfix
    //   postfix := primary ('.' field)*
    //   primary := literal | x | f(e, ...) | C | C(e, ...) | C { f: e, g } | (e) | (e, ...) | ()
    //            | [e, ...] | [e, ..xs] | fail(e, loc: e) | error(d, e, loc: e) | $loc | $loc(x)
    //            | let p (: T)? = e in e | if e then e else e | match e with | p -> e | ...
    //
    // `let`, `if` and `match` extend as far to the right as possible (also as an operand), as in
    // ML: on one line, a `match` nested in an arm takes all the following arms. `e1; e2` binds
    // loosest: a `let` body, a `match` arm and the `then` branch take a sequence, but the `else`
    // branch does not (`if c then a else b; d` runs `d` either way).
    //
    // A body that starts on a line of its own is a block: each line in its column is a step, a
    // `let` whose scope is the rest of the block, or an expression that comes before it. So a
    // block needs no `in` and `;` (`body`, `block`).

    pub fn expr(&mut self) -> PResult<Expr> {
        // `e1; e2` binds loosest of all
        let e = self.step()?;
        if self.at(&Tok::Semi) && !self.next_line(self.pos + 1) {
            self.bump();
            let rest = self.nested(Self::expr)?;
            let span = e.span.to(rest.span);
            return Ok(Expr { kind: ExprKind::Seq(Box::new(e), Box::new(rest)), span });
        }
        Ok(e)
    }

    /// What comes after `=`, `->`, `then`, `else`, ...: a block, or an expression that starts on the
    /// same line
    fn body(&mut self) -> PResult<Expr> {
        if !self.toks[self.pos].first || self.at(&Tok::Outdent) {
            return self.expr();
        }
        let outer = (self.edge, std::mem::take(&mut self.unplaced));
        self.edge = Edge { col: self.toks[self.pos].col as i64, block: true };
        self.anchor = self.pos;
        let r = self.block();
        (self.edge, self.unplaced) = outer;
        r
    }

    /// The lines of a block from the one at the cursor on
    fn block(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let e = if self.eat(&Tok::Kw(Kw::Let)) {
            let (p, ty, v) = self.let_head()?;
            let has_in = self.eat(&Tok::Kw(Kw::In));
            let below = self.next_line(self.pos);
            if !below && !has_in {
                if let Tok::Outdent | Tok::Eof | Tok::RParen | Tok::RBracket | Tok::RBrace | Tok::Comma = self.peek() {
                    let d = Diagnostic::error(lo.to(v.span), "nothing comes after this `let`");
                    self.diags.push(d.note("the value of a block is that of its last line; a `let` gives a name to be used on the lines below"));
                    return Err(Reported);
                }
                return self.odd_line("`in`, or the next line in the column of the `let`");
            }
            let body = if below { self.step_below()? } else { self.expr()? };
            let span = lo.to(body.span);
            let e = Expr { kind: ExprKind::Let(p, ty, Box::new(v), Box::new(body)), span };
            if below {
                return Ok(e);
            }
            e
        } else {
            self.step()?
        };
        let more = self.eat(&Tok::Semi);
        let rest = if self.next_line(self.pos) {
            self.step_below()?
        } else if more {
            self.nested(Self::block)?
        } else {
            let t = &self.toks[self.pos];
            // Ends of the block, or of the bracket or part of an expression that it is in
            let ends = goes_on(&t.tok) || matches!(t.tok, Tok::Comma | Tok::Arrow | Tok::RParen | Tok::RBracket | Tok::RBrace | Tok::Eof);
            if t.first && !ends && !self.at(&Tok::Outdent) {
                return self.odd_line("an operator, or a line in the column of the ones above");
            }
            return Ok(e);
        };
        let span = e.span.to(rest.span);
        Ok(Expr { kind: ExprKind::Seq(Box::new(e), Box::new(rest)), span })
    }

    fn step_below(&mut self) -> PResult<Expr> {
        self.anchor = self.pos;
        self.nested(Self::block)
    }

    /// An error at a line that is neither the next step of the block nor goes on with the last
    fn odd_line<T>(&mut self, what: &str) -> PResult<T> {
        let d = Diagnostic::error(self.span(), format!("expected {}, found {}", what, self.found()));
        self.diags.push(if self.toks[self.pos].first { d.note(INDENT) } else { d });
        Err(Reported)
    }

    /// After `let`: `p: T = e`
    fn let_head(&mut self) -> PResult<(Pat, Option<TypeExpr>, Expr)> {
        let p = self.pattern()?;
        let ty = if self.eat(&Tok::Colon) { Some(self.type_expr()?) } else { None };
        self.expect(&Tok::Eq, "`=`")?;
        Ok((p, ty, self.delimited_expr()?))
    }

    /// `x := e` (in the clauses of a handler) or an expression without `;`
    fn step(&mut self) -> PResult<Expr> {
        if let (Tok::LIdent(_), Tok::ColonEq) = (self.peek(), self.peek_at(1)) {
            let x = self.lident("the state")?;
            self.bump();
            let e = if self.toks[self.pos].first { self.body()? } else { self.binary(0)? };
            let span = x.span.to(e.span);
            return Ok(Expr { kind: ExprKind::Assign(x, Box::new(e)), span });
        }
        self.binary(0)
    }

    /// An expression up to a closing bracket or keyword, where `|` is the bitwise or again.
    fn delimited_expr(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.in_arm, false);
        let r = self.body();
        self.in_arm = saved;
        r
    }

    /// The body of a `match` arm, an alternative or a handler's clause, which ends at a `|` (the
    /// next one).
    fn arm_body(&mut self) -> PResult<Expr> {
        let saved = std::mem::replace(&mut self.in_arm, true);
        let r = self.body();
        self.in_arm = saved;
        r
    }

    /// `a | b | ...`, with or without a `|` before the first. Those at the start of a line stand
    /// below each other, and the lines of what they are before are indented more. `arms`: of a `match`
    /// that may be in a clause of a handler.
    fn bars<T>(&mut self, arms: bool, mut one: impl FnMut(&mut Self) -> PResult<T>) -> PResult<Vec<T>> {
        let mut out = Vec::new();
        let outer = self.edge;
        let mut col: Option<u32> = None;
        self.unplaced += 1;
        for n in 0.. {
            let bar = &self.toks[self.pos];
            // `| op(` is the next clause of a handler, as no pattern starts so
            if n > 0 && arms && !bar.first && matches!((self.peek_at(1), self.peek_at(2)), (Tok::LIdent(_), Tok::LParen)) {
                break;
            }
            if self.at(&Tok::Bar) {
                let d = match col {
                    // It could be meant to go on with an outer list
                    None if n > 0 && bar.first && self.unplaced > 1 => {
                        let d = Diagnostic::error(bar.span, "it is not clear which of the nested `match`es this `|` goes on with");
                        Some(d.note("start the arms of a nested `match` on lines of their own"))
                    }
                    Some(c) if bar.first && bar.col != c => {
                        let d = Diagnostic::error(bar.span, "this `|` is not below those that it goes on with");
                        Some(d.note("the `|` of one list stand below each other, and those of a nested `match` further to the right"))
                    }
                    _ => None,
                };
                if bar.first && col.is_none() {
                    col = Some(bar.col);
                    self.unplaced -= 1;
                }
                if let Some(d) = d {
                    self.diags.push(d);
                    return Err(Reported);
                }
                self.bump();
            } else if n > 0 {
                break;
            }
            if let Some(c) = col {
                self.edge = Edge { col: c as i64, block: false };
            }
            out.push(one(self)?);
            self.edge = outer;
        }
        if col.is_none() {
            self.unplaced -= 1;
        }
        Ok(out)
    }

    /// The arguments of a call after `(`: positional ones, then keyword ones (`loc: e`).
    fn call_args(&mut self) -> PResult<CallArgs> {
        let mut args = Vec::new();
        let mut kwargs: Vec<(Name, Expr)> = Vec::new();
        while !self.at(&Tok::RParen) {
            if let (Tok::LIdent(k), Tok::Colon) = (self.peek().clone(), self.peek_at(1).clone()) {
                let ks = self.bump().span;
                self.bump();
                kwargs.push((Spanned::new(k, ks), self.delimited_expr()?));
            } else {
                let e = self.delimited_expr()?;
                if !kwargs.is_empty() {
                    self.diags.error(e.span, "positional arguments come before keyword arguments (`name: e`)");
                    return Err(Reported);
                }
                args.push(e);
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
        Ok((args, kwargs, hi))
    }

    /// Whether the token after the next one starts right where the next one ends (`<<` is two
    /// `<` tokens, so that `List<List<int>>` lexes)
    fn adjacent(&self, tok: &Tok) -> bool {
        self.peek_at(1) == tok && self.toks[self.pos].span.hi == self.toks[self.pos + 1].span.lo
    }

    /// The binary operator at the cursor: (operator, number of tokens, precedence). `None` is
    /// `++`. Precedence as in C, loosest first (§3.5); all are left-associative but `++`.
    fn op_info(&self) -> Option<(Option<BinOp>, usize, u8)> {
        use BinOp::*;
        Some(match self.peek() {
            Tok::OrOr => (Some(Or), 1, 1),
            Tok::AndAnd => (Some(And), 1, 2),
            Tok::Bar if !self.in_arm => (Some(BitOr), 1, 3),
            Tok::Caret => (Some(BitXor), 1, 4),
            Tok::Amp => (Some(BitAnd), 1, 5),
            Tok::EqEq => (Some(Eq), 1, 6),
            Tok::NotEq => (Some(Ne), 1, 6),
            Tok::Lt if self.adjacent(&Tok::Lt) => (Some(Shl), 2, 9),
            Tok::Gt if self.adjacent(&Tok::Gt) => (Some(Shr), 2, 9),
            Tok::Lt if self.adjacent(&Tok::Eq) => (Some(Le), 2, 7),
            Tok::Gt if self.adjacent(&Tok::Eq) => (Some(Ge), 2, 7),
            Tok::Lt => (Some(Lt), 1, 7),
            Tok::Gt => (Some(Gt), 1, 7),
            Tok::PlusPlus => (None, 1, 8),
            Tok::Plus => (Some(Add), 1, 10),
            Tok::Minus => (Some(Sub), 1, 10),
            Tok::Star => (Some(Mul), 1, 11),
            Tok::Slash => (Some(Div), 1, 11),
            Tok::Percent => (Some(Rem), 1, 11),
            _ => return None,
        })
    }

    fn binary(&mut self, min: u8) -> PResult<Expr> {
        // The operators of this chain do not nest inside those of the expression before it
        let outer = std::mem::take(&mut self.height);
        let mut l = self.unary()?;
        while let Some((op, ntoks, prec)) = self.op_info() {
            if prec < min {
                break;
            }
            for _ in 0..ntoks {
                self.bump();
            }
            // `++` is right-associative
            let r = self.nested(|p| p.binary(if op.is_none() { prec } else { prec + 1 }))?;
            self.wrap(1)?;
            let span = l.span.to(r.span);
            let kind = match op {
                Some(op) => ExprKind::Binary(op, Box::new(l), Box::new(r)),
                None => ExprKind::Append(Box::new(l), Box::new(r)),
            };
            l = Expr { kind, span };
            // Comparisons do not associate: `a < b < c` and `a == b == c` are errors
            if let (Some(op), 6 | 7) = (op, prec) {
                if let Some((Some(next), n, p)) = self.op_info() {
                    if p == prec {
                        let sp = self.span().to(self.toks[self.pos + n - 1].span);
                        self.diags.error(
                            sp,
                            format!("`{}` cannot follow `{}` without parentheses: comparisons do not chain", next.spelling(), op.spelling()),
                        );
                        return Err(Reported);
                    }
                }
            }
        }
        self.height = self.height.max(outer);
        Ok(l)
    }

    fn unary(&mut self) -> PResult<Expr> {
        self.nested(Self::unary_inner)
    }

    fn unary_inner(&mut self) -> PResult<Expr> {
        if self.at(&Tok::Bang) {
            let lo = self.bump().span;
            let e = self.unary()?;
            let span = lo.to(e.span);
            return Ok(Expr { kind: ExprKind::Not(Box::new(e)), span });
        }
        if let Tok::Minus | Tok::Tilde = self.peek() {
            let op = if self.at(&Tok::Minus) { UnOp::Neg } else { UnOp::BitNot };
            let lo = self.bump().span;
            let e = self.unary()?;
            let span = lo.to(e.span);
            return Ok(Expr { kind: ExprKind::Unary(op, Box::new(e)), span });
        }
        let mut e = self.primary()?;
        while self.eat(&Tok::Dot) {
            let f = self.lident("a field name after `.`")?;
            self.wrap(1)?;
            let span = e.span.to(f.span);
            e = Expr { kind: ExprKind::Field(Box::new(e), f), span };
        }
        Ok(e)
    }

    fn args(&mut self, close: Tok, what: &str) -> PResult<(Vec<Expr>, Span)> {
        let mut es = Vec::new();
        while !self.at(&close) {
            es.push(self.delimited_expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        let hi = self.expect(&close, what)?;
        Ok((es, hi))
    }

    fn primary(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let mk = |kind, span| Ok(Expr { kind, span });
        match self.peek().clone() {
            Tok::LIdent(s) => {
                self.bump();
                if self.eat(&Tok::LParen) {
                    let (mut args, mut kwargs, hi) = self.call_args()?;
                    if s == "fail" {
                        if args.len() != 1 {
                            self.diags.error(lo.to(hi), "`fail` takes one argument, the message, and `loc:`: `fail(\"bad input\", loc: l)`");
                            return Err(Reported);
                        }
                        if let Some((k, _)) = kwargs.iter().find(|(k, _)| k.node != "loc") {
                            self.diags.error(k.span, format!("unknown keyword argument `{}` (`fail` takes `loc:`)", k.node));
                            return Err(Reported);
                        }
                        if let Some((k, _)) = kwargs.get(1) {
                            self.diags.error(k.span, "`loc:` is given twice");
                            return Err(Reported);
                        }
                        let at = kwargs.pop().map(|(_, e)| Box::new(e));
                        return mk(ExprKind::Fail(Box::new(args.pop().unwrap()), at), lo.to(hi));
                    }
                    return mk(ExprKind::Call(Spanned::new(s, lo), args, kwargs), lo.to(hi));
                }
                mk(ExprKind::Var(s), lo)
            }
            Tok::UIdent(s) => {
                self.bump();
                let name = Spanned::new(s, lo);
                if self.eat(&Tok::LParen) {
                    let (args, hi) = self.args(Tok::RParen, "`,` or `)`")?;
                    if args.is_empty() {
                        self.diags.error(lo.to(hi), format!("a constructor without arguments is written just `{}`", name.node));
                        return Err(Reported);
                    }
                    return mk(ExprKind::Ctor(name, args), lo.to(hi));
                }
                if self.eat(&Tok::LBrace) {
                    let mut fields = Vec::new();
                    while !self.at(&Tok::RBrace) {
                        let f = self.lident("a field name")?;
                        let e = if self.eat(&Tok::Colon) {
                            self.delimited_expr()?
                        } else {
                            // Shorthand: `C { x }` means `C { x: x }`
                            Expr { kind: ExprKind::Var(f.node.clone()), span: f.span }
                        };
                        fields.push((f, e));
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    let hi = self.expect(&Tok::RBrace, "`,` or `}`")?;
                    return mk(ExprKind::CtorRecord(name, fields), lo.to(hi));
                }
                mk(ExprKind::Ctor(name, vec![]), lo)
            }
            Tok::Int(n) => {
                self.bump();
                mk(ExprKind::Int(n), lo)
            }
            Tok::Float(f) => {
                self.bump();
                mk(ExprKind::Float(f), lo)
            }
            Tok::Str(s) => {
                self.bump();
                mk(ExprKind::Str(s), lo)
            }
            Tok::Kw(Kw::True) | Tok::Kw(Kw::False) => {
                let b = self.bump().tok == Tok::Kw(Kw::True);
                mk(ExprKind::Bool(b), lo)
            }
            Tok::Dollar(name) => {
                self.bump();
                if name == "text" {
                    if !self.in_token {
                        self.diags.error(lo, "`$text` is the text of a token, and only the value of a `token` declaration can use it");
                        return Err(Reported);
                    }
                    return mk(ExprKind::Var("$text".into()), lo);
                }
                if name != "loc" {
                    self.diags.error(lo, format!("unknown special variable `${}` (there are `$loc` and, in a `token`, `$text`)", name));
                    return Err(Reported);
                }
                // `$loc(x)`, with or without spaces.
                if self.at(&Tok::LParen) && matches!(self.peek_at(1), Tok::LIdent(_)) && self.peek_at(2) == &Tok::RParen {
                    self.bump();
                    let x = self.lident("a binder name")?;
                    let hi = self.bump().span;
                    return mk(ExprKind::Loc(Some(x)), lo.to(hi));
                }
                mk(ExprKind::Loc(None), lo)
            }
            Tok::LParen => {
                self.bump();
                let (mut es, hi) = self.args(Tok::RParen, "`,` or `)`")?;
                match es.len() {
                    0 => mk(ExprKind::Unit, lo.to(hi)),
                    1 if self.toks[self.pos - 2].tok != Tok::Comma => {
                        let mut e = es.pop().unwrap();
                        e.span = lo.to(hi);
                        Ok(e)
                    }
                    _ => mk(ExprKind::Tuple(es), lo.to(hi)),
                }
            }
            Tok::LBracket => {
                self.bump();
                self.list_expr(lo)
            }
            Tok::LBrace => {
                // `{ r with f: e, ... }`
                self.bump();
                let base = self.delimited_expr()?;
                if !self.eat(&Tok::Kw(Kw::With)) {
                    self.diags.push(
                        Diagnostic::error(lo, "expected an expression, found `{`")
                            .note("braces are for the fields of records and for record updates, `{ r with f: e }`"),
                    );
                    return Err(Reported);
                }
                let mut fields = Vec::new();
                while !self.at(&Tok::RBrace) {
                    let f = self.lident("a field name")?;
                    let e = if self.eat(&Tok::Colon) {
                        self.delimited_expr()?
                    } else {
                        // Shorthand: `{ r with x }` means `{ r with x: x }`
                        Expr { kind: ExprKind::Var(f.node.clone()), span: f.span }
                    };
                    fields.push((f, e));
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RBrace, "`,` or `}`")?;
                if fields.is_empty() {
                    self.diags.error(lo.to(hi), "a record update needs at least one field, e.g. `{ r with f: e }`");
                    return Err(Reported);
                }
                mk(ExprKind::Update(Box::new(base), fields), lo.to(hi))
            }
            Tok::Kw(Kw::Let) => {
                self.bump();
                let (p, ty, e) = self.let_head()?;
                if !self.eat(&Tok::Kw(Kw::In)) {
                    let d = Diagnostic::error(self.span(), format!("expected `in`, found {}", self.found()));
                    self.diags.push(d.note("a `let` without `in` starts a line of a block: `let x = a`, and what uses it below"));
                    return Err(Reported);
                }
                let body = self.body()?;
                let span = lo.to(body.span);
                mk(ExprKind::Let(p, ty, Box::new(e), Box::new(body)), span)
            }
            Tok::Kw(Kw::If) => {
                self.bump();
                let c = self.delimited_expr()?;
                self.expect(&Tok::Kw(Kw::Then), "`then`")?;
                let t = self.delimited_expr()?;
                if !self.eat(&Tok::Kw(Kw::Else)) {
                    let sp = self.span();
                    self.diags.error(sp, format!("expected `else`, found {} (every `if` needs an `else` branch)", self.found()));
                    return Err(Reported);
                }
                // `if c then a else b; d` is `(if c then a else b); d`, as in OCaml
                let e = if self.toks[self.pos].first { self.body()? } else { self.step()? };
                let span = lo.to(e.span);
                mk(ExprKind::If(Box::new(c), Box::new(t), Box::new(e)), span)
            }
            Tok::Kw(Kw::Match) => {
                self.bump();
                let scrut = self.delimited_expr()?;
                self.expect(&Tok::Kw(Kw::With), "`with`")?;
                let arms = self.bars(self.in_arm, Self::arm)?;
                let span = lo.to(self.prev_span());
                mk(ExprKind::Match(Box::new(scrut), arms), span)
            }
            Tok::Kw(Kw::Error) => {
                // The report operation `error(d, msg, loc: l)`
                self.bump();
                self.expect(&Tok::LParen, "`(`: `error(Diagnostic, \"message\")` reports an error in a check function")?;
                let (args, kwargs, hi) = self.call_args()?;
                mk(ExprKind::Call(Spanned::new("error".to_string(), lo), args, kwargs), lo.to(hi))
            }
            _ => self.err("an expression"),
        }
    }

    /// `p if guard -> body`
    fn arm(&mut self) -> PResult<Arm> {
        let pat = self.pattern()?;
        if matches!(pat.kind, PatKind::Var(_)) && self.at(&Tok::LParen) {
            self.diags.push(
                Diagnostic::error(pat.span.to(self.span()), "this is not a pattern (constructors are capitalized)")
                    .note("if it is the next clause of a handler, a bracket before it is not closed"),
            );
            return Err(Reported);
        }
        if self.arrow_at(self.pos) {
            let d = Diagnostic::error(self.span().to(self.toks[self.pos + 1].span), "expected `->` or `if` and a guard, found `<-`");
            self.diags.push(d.note("a `match` in front of the `|` of a list comprehension goes in parentheses: `[(match x with ...) | x <- xs]`"));
            return Err(Reported);
        }
        let guard = if self.eat(&Tok::Kw(Kw::If)) { Some(self.delimited_expr()?) } else { None };
        self.expect(&Tok::Arrow, if guard.is_some() { "`->`" } else { "`->` or `if` and a guard" })?;
        Ok(Arm { pat, guard, body: self.arm_body()? })
    }

    /// Whether `|` and a later `<-` are between here and the end of the bracket (`all`: or the next
    /// comma), outside of other brackets
    fn arrow_ahead(&self, all: bool) -> bool {
        let (mut depth, mut bar) = (0, !all);
        for k in self.pos..self.toks.len() {
            match self.toks[k].tok {
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::RBrace if depth == 0 => return false,
                Tok::RParen | Tok::RBracket | Tok::RBrace => depth -= 1,
                Tok::Comma if depth == 0 && !all => return false,
                Tok::Bar if depth == 0 => bar = true,
                Tok::Lt if depth == 0 && bar && self.arrow_at(k) => return true,
                Tok::Eof => return false,
                _ => {}
            }
        }
        false
    }

    /// Whether `<-` is at token `k` (it is no token: `a <-1` compares)
    fn arrow_at(&self, k: usize) -> bool {
        self.toks[k].tok == Tok::Lt && self.toks.get(k + 1).is_some_and(|t| t.tok == Tok::Minus && t.span.lo == self.toks[k].span.hi)
    }

    /// After `[`: `e | p <- xs, cond, let q = a]`
    fn comprehension(&mut self, lo: Span) -> PResult<Expr> {
        let e = self.arm_body()?;
        self.expect(&Tok::Bar, "`|` and `x <- xs`")?;
        let mut quals = Vec::new();
        loop {
            quals.push(if self.eat(&Tok::Kw(Kw::Let)) {
                let (p, ty, e) = self.let_head()?;
                Qual::Let(p, ty, e)
            } else if self.arrow_ahead(false) {
                let p = self.pattern()?;
                if !self.arrow_at(self.pos) {
                    return self.err("`<-`");
                }
                self.bump();
                self.bump();
                Qual::Gen(p, self.delimited_expr()?)
            } else {
                Qual::Cond(self.delimited_expr()?)
            });
            if !self.eat(&Tok::Comma) || self.at(&Tok::RBracket) {
                break;
            }
        }
        let hi = self.expect(&Tok::RBracket, "`,` or `]`")?;
        self.wrap(quals.len())?;
        Ok(Expr { kind: ExprKind::Comp(Box::new(e), quals), span: lo.to(hi) })
    }

    /// After `[`: `[a, b]`, `[a, b, ..rest]` or a comprehension.
    fn list_expr(&mut self, lo: Span) -> PResult<Expr> {
        if self.arrow_ahead(true) {
            return self.comprehension(lo);
        }
        let mut es = Vec::new();
        let mut rest = None;
        while !self.at(&Tok::RBracket) {
            if self.eat(&Tok::DotDot) {
                rest = Some(self.delimited_expr()?);
                break;
            }
            es.push(self.delimited_expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        let hi = self.expect(&Tok::RBracket, if rest.is_some() { "`]` (`..rest` must come last)" } else { "`,` or `]`" })?;
        let span = lo.to(hi);
        let Some(mut tail) = rest else {
            return Ok(Expr { kind: ExprKind::List(es), span });
        };
        if es.is_empty() {
            self.diags.error(span, "`[..xs]` needs at least one element before `..`");
            return Err(Reported);
        }
        self.wrap(es.len())?;
        for e in es.into_iter().rev() {
            tail = Expr { kind: ExprKind::Cons(Box::new(e), Box::new(tail)), span };
        }
        Ok(tail)
    }

    // ---------- Patterns ----------
    //
    //   pattern := single ('|' single)*        or-pattern
    //   single  := x @ single | _ | x | literal | () | (p) | (p, ...) | [p, ...] | [p, ..rest]
    //            | C | C(p, ...) | C(..) | C { f: p, g, .. }

    /// A `|` in a pattern. At the start of a line, those of an arm's pattern stand below the arm's.
    fn or_bar(&self) -> bool {
        let t = &self.toks[self.pos];
        self.at(&Tok::Bar) || t.tok == Tok::Bar && !self.edge.block && t.col as i64 == self.edge.col
    }

    fn pattern(&mut self) -> PResult<Pat> {
        let first = self.single_pat()?;
        if !self.or_bar() {
            return Ok(first);
        }
        let mut ps = vec![first];
        while self.or_bar() {
            self.bump();
            ps.push(self.single_pat()?);
        }
        let span = ps[0].span.to(ps.last().unwrap().span);
        Ok(Pat { kind: PatKind::Or(ps), span })
    }

    fn single_pat(&mut self) -> PResult<Pat> {
        self.nested(Self::single_pat_inner)
    }

    fn single_pat_inner(&mut self) -> PResult<Pat> {
        let lo = self.span();
        let mk = |kind, span| Ok(Pat { kind, span });
        match self.peek().clone() {
            Tok::Underscore => {
                self.bump();
                mk(PatKind::Wild, lo)
            }
            Tok::LIdent(s) => {
                self.bump();
                if self.eat(&Tok::At) {
                    let inner = self.single_pat()?;
                    let span = lo.to(inner.span);
                    return mk(PatKind::As(Spanned::new(s, lo), Box::new(inner)), span);
                }
                mk(PatKind::Var(s), lo)
            }
            Tok::UIdent(s) => {
                self.bump();
                let name = Spanned::new(s, lo);
                if self.eat(&Tok::LParen) {
                    if self.at(&Tok::DotDot) && self.peek_at(1) == &Tok::RParen {
                        self.bump();
                        let hi = self.bump().span;
                        return mk(PatKind::CtorRecord(name, vec![], true), lo.to(hi));
                    }
                    let mut ps = Vec::new();
                    while !self.at(&Tok::RParen) {
                        ps.push(self.pattern()?);
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
                    if ps.is_empty() {
                        self.diags.error(lo.to(hi), format!("a constructor without arguments is written just `{}`", name.node));
                        return Err(Reported);
                    }
                    return mk(PatKind::Ctor(name, ps), lo.to(hi));
                }
                if self.eat(&Tok::LBrace) {
                    let mut fields = Vec::new();
                    let mut rest = false;
                    while !self.at(&Tok::RBrace) {
                        if self.eat(&Tok::DotDot) {
                            rest = true;
                            break;
                        }
                        let f = self.lident("a field name or `..`")?;
                        let p = if self.eat(&Tok::Colon) {
                            self.pattern()?
                        } else {
                            Pat { kind: PatKind::Var(f.node.clone()), span: f.span }
                        };
                        fields.push((f, p));
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    let hi = self.expect(&Tok::RBrace, if rest { "`}` (`..` must come last)" } else { "`,` or `}`" })?;
                    return mk(PatKind::CtorRecord(name, fields, rest), lo.to(hi));
                }
                mk(PatKind::Ctor(name, vec![]), lo)
            }
            Tok::Int(n) => {
                self.bump();
                mk(PatKind::Int(n), lo)
            }
            Tok::Str(s) => {
                self.bump();
                mk(PatKind::Str(s), lo)
            }
            Tok::Kw(Kw::True) | Tok::Kw(Kw::False) => {
                let b = self.bump().tok == Tok::Kw(Kw::True);
                mk(PatKind::Bool(b), lo)
            }
            Tok::LParen => {
                self.bump();
                let mut ps = Vec::new();
                let mut trailing = false;
                while !self.at(&Tok::RParen) {
                    ps.push(self.pattern()?);
                    trailing = self.eat(&Tok::Comma);
                    if !trailing {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
                match ps.len() {
                    0 => mk(PatKind::Unit, lo.to(hi)),
                    1 if !trailing => {
                        let mut p = ps.pop().unwrap();
                        p.span = lo.to(hi);
                        Ok(p)
                    }
                    _ => mk(PatKind::Tuple(ps), lo.to(hi)),
                }
            }
            Tok::LBracket => {
                self.bump();
                let mut ps = Vec::new();
                let mut rest = None;
                while !self.at(&Tok::RBracket) {
                    if self.at(&Tok::DotDot) {
                        let dsp = self.bump().span;
                        rest = Some(if self.at(&Tok::RBracket) { Pat { kind: PatKind::Wild, span: dsp } } else { self.single_pat()? });
                        break;
                    }
                    ps.push(self.pattern()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RBracket, if rest.is_some() { "`]` (`..rest` must come last)" } else { "`,` or `]`" })?;
                let span = lo.to(hi);
                let Some(mut tail) = rest else {
                    return mk(PatKind::List(ps), span);
                };
                self.wrap(ps.len())?;
                for p in ps.into_iter().rev() {
                    tail = Pat { kind: PatKind::Cons(Box::new(p), Box::new(tail)), span };
                }
                Ok(tail)
            }
            _ => self.err("a pattern"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The deepest expressions, types and symbols the parser takes go through every pass on the
    /// stack of a test's thread (2 MB); the generators too.
    #[test]
    fn nesting_fits_the_stack() {
        let n = MAX_NESTING - 5;
        let fns = [
            format!("fn f(x: int) -> int = {}x{}", "(".repeat(n), ")".repeat(n)),
            format!("fn f(x: int) -> int = {}x", "-".repeat(n)),
            format!("fn f(x: int) -> int = x{}", " + 1".repeat(n)),
            format!("fn f(x: ()) -> int = {}1", "x; ".repeat(n)),
            format!("fn f(x: int) -> int = {}x", "if x == 1 then 2 else ".repeat(n / 2)),
            format!("fn f(x: int) -> int = {}x", "let x = x + 1 in ".repeat(n / 2)),
            format!("fn f(x: List<int>) -> int = match x with [{}..r] -> 1 | _ -> 0", "_, ".repeat(n)),
            format!("fn f(x: {}int{}) -> int = 0", "List<".repeat(n), ">".repeat(n)),
        ];
        for f in fns {
            let spec = format!("grammar G\ntoken A = /a/\n{}\nstart s\nrule s = | A -> 1\n", f);
            let out = crate::check("t", &spec);
            assert!(!out.diags.has_errors(), "{}: {:?}", &f[..60], out.diags);
            #[cfg(not(debug_assertions))]
            for t in ["python", "go", "rust", "java", "c", "cpp", "ocaml", "ts"] {
                crate::compile_target(t, "t", &spec).unwrap();
            }
        }
    }
}
