//! Recursive-descent parser for `.polyacc` specs. On error, skips to the next declaration and continues.

use crate::ast::*;
use crate::diag::Diagnostics;
use crate::lexer::{Kw, Tok, Token};
use crate::span::{Span, Spanned};

type PResult<T> = Result<T, ()>;

pub struct Parser<'d> {
    toks: Vec<Token>,
    pos: usize,
    diags: &'d mut Diagnostics,
}

pub fn parse(toks: Vec<Token>, diags: &mut Diagnostics) -> Option<Spec> {
    let mut p = Parser { toks, pos: 0, diags };
    p.spec().ok()
}

impl<'d> Parser<'d> {
    // ---------- Primitives ----------

    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        let i = (self.pos + n).min(self.toks.len() - 1);
        &self.toks[i].tok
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
        let msg = format!("expected {}, found {}", what, self.peek().describe());
        let sp = self.span();
        self.diags.error(sp, msg);
        Err(())
    }

    fn expect(&mut self, t: &Tok, what: &str) -> PResult<Span> {
        if self.at(t) {
            Ok(self.bump().span)
        } else {
            self.err(what)
        }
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

    fn at_decl_start(&self) -> bool {
        match self.peek() {
            Tok::Kw(Kw::Data | Kw::Token | Kw::Skip | Kw::Start | Kw::Rule | Kw::Extern | Kw::Grammar) => true,
            Tok::Directive(d) => matches!(d.as_str(), "left" | "right" | "nonassoc" | "inline"),
            Tok::Eof => true,
            _ => false,
        }
    }

    fn recover(&mut self, decl_start: usize) {
        // Advance one token only if we failed at the start of a declaration (prevents infinite loops).
        // If we failed midway, the current position may start the next declaration, so don't advance.
        if self.pos == decl_start && !matches!(self.peek(), Tok::Eof) {
            self.bump();
        }
        while !self.at_decl_start() {
            self.bump();
        }
    }

    // ---------- Declarations ----------

    fn spec(&mut self) -> PResult<Spec> {
        if !self.at(&Tok::Kw(Kw::Grammar)) {
            return self.err("`grammar <Name>` at the beginning of the file");
        }
        self.bump();
        let name = self.uident("a grammar name (capitalized identifier)")?;
        let mut decls = Vec::new();
        while !self.at(&Tok::Eof) {
            let start = self.pos;
            match self.decl() {
                Ok(d) => decls.push(d),
                Err(()) => self.recover(start),
            }
        }
        Ok(Spec { name, decls })
    }

    fn decl(&mut self) -> PResult<Decl> {
        match self.peek().clone() {
            Tok::Kw(Kw::Data) => self.data_decl(),
            Tok::Kw(Kw::Token) => self.token_decl(),
            Tok::Kw(Kw::Skip) => {
                self.bump();
                if let Tok::Regex(r) = self.peek().clone() {
                    let sp = self.bump().span;
                    Ok(Decl::Skip(Spanned::new(r, sp)))
                } else {
                    self.err("a regex `/.../` after `skip`")
                }
            }
            Tok::Kw(Kw::Start) => {
                self.bump();
                let mut names = vec![self.lident("a rule name")?];
                while let Tok::LIdent(_) = self.peek() {
                    names.push(self.lident("a rule name")?);
                }
                Ok(Decl::Start(names))
            }
            Tok::Kw(Kw::Extern) => self.extern_decl(),
            Tok::Kw(Kw::Rule) => self.rule_decl(false),
            Tok::Kw(Kw::Grammar) => {
                let sp = self.span();
                self.diags.error(sp, "`grammar` may appear only once, at the beginning of the file");
                Err(())
            }
            Tok::Directive(d) => match d.as_str() {
                "left" | "right" | "nonassoc" => {
                    let start = self.bump().span;
                    let assoc = match d.as_str() {
                        "left" => Assoc::Left,
                        "right" => Assoc::Right,
                        _ => Assoc::Nonassoc,
                    };
                    let mut syms = Vec::new();
                    loop {
                        match self.peek().clone() {
                            Tok::UIdent(s) => {
                                let sp = self.bump().span;
                                syms.push(SymRef::Name(Spanned::new(s, sp)));
                            }
                            Tok::Str(s) => {
                                let sp = self.bump().span;
                                syms.push(SymRef::Literal(Spanned::new(s, sp)));
                            }
                            _ => break,
                        }
                    }
                    if syms.is_empty() {
                        return self.err("a token name or literal");
                    }
                    let sp = start.to(self.prev_span());
                    Ok(Decl::Prec(assoc, syms, sp))
                }
                "inline" => {
                    self.bump();
                    if !self.at(&Tok::Kw(Kw::Rule)) {
                        return self.err("`rule` after `%inline`");
                    }
                    self.rule_decl(true)
                }
                _ => {
                    let sp = self.span();
                    self.diags.error(sp, format!("unknown directive `%{}`", d));
                    Err(())
                }
            },
            _ => self.err("a declaration (`data`, `token`, `skip`, `rule`, `start`, `extern`, `%left`, ...)"),
        }
    }

    fn data_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span; // data
        let name = self.uident("a type name (capitalized identifier)")?;
        self.expect(&Tok::Eq, "`=`")?;
        let mut ctors = vec![self.ctor_def()?];
        while self.eat(&Tok::Bar) {
            ctors.push(self.ctor_def()?);
        }
        let span = kw.to(self.prev_span());
        Ok(Decl::Data(TypeDef { name, ctors, span }))
    }

    fn ctor_def(&mut self) -> PResult<CtorDef> {
        let name = self.uident("a constructor name (capitalized identifier)")?;
        let args = if self.at(&Tok::LBrace) {
            CtorArgs::Record(self.record_fields()?)
        } else {
            let mut tys = Vec::new();
            // A lowercase name cannot start a declaration, so it can only be a misspelled type here
            while self.starts_type_atom() || matches!(self.peek(), Tok::LIdent(_)) {
                tys.push(self.type_atom()?);
            }
            if tys.is_empty() {
                CtorArgs::None
            } else {
                CtorArgs::Tuple(tys)
            }
        };
        let span = name.span.to(self.prev_span());
        Ok(CtorDef { name, args, span })
    }

    /// `{ f :: T, g, h :: U }`
    fn record_fields(&mut self) -> PResult<Vec<FieldDef>> {
        self.expect(&Tok::LBrace, "`{`")?;
        let mut fields = Vec::new();
        while !self.at(&Tok::RBrace) {
            let mut names = vec![self.lident("a field name")?];
            while self.eat(&Tok::Comma) {
                names.push(self.lident("a field name")?);
            }
            self.expect(&Tok::ColonColon, "`::` and the field type")?;
            let ty = self.type_expr()?;
            for name in names {
                fields.push(FieldDef { name, ty: ty.clone() });
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RBrace, "`,` or `}`")?;
        Ok(fields)
    }

    fn starts_type_atom(&self) -> bool {
        matches!(self.peek(), Tok::UIdent(_) | Tok::LBracket | Tok::LParen)
    }

    /// A type, possibly applied: `Maybe Expr`, `[Expr]`, `(Int, String)`.
    fn type_expr(&mut self) -> PResult<TypeExpr> {
        if let Tok::UIdent(s) = self.peek().clone() {
            let sp = self.bump().span;
            let mut args = Vec::new();
            while self.starts_type_atom() {
                args.push(self.type_atom()?);
            }
            if args.is_empty() {
                return Ok(TypeExpr { kind: TypeExprKind::Name(s), span: sp });
            }
            let span = sp.to(args.last().unwrap().span);
            return Ok(TypeExpr { kind: TypeExprKind::App(Spanned::new(s, sp), args), span });
        }
        self.type_atom()
    }

    fn type_atom(&mut self) -> PResult<TypeExpr> {
        let lo = self.span();
        match self.peek().clone() {
            Tok::UIdent(s) => {
                self.bump();
                Ok(TypeExpr { kind: TypeExprKind::Name(s), span: lo })
            }
            Tok::LBracket => {
                self.bump();
                let inner = self.type_expr()?;
                let hi = self.expect(&Tok::RBracket, "`]`")?;
                Ok(TypeExpr { kind: TypeExprKind::List(Box::new(inner)), span: lo.to(hi) })
            }
            Tok::LParen => {
                self.bump();
                if self.at(&Tok::RParen) {
                    let hi = self.bump().span;
                    return Ok(TypeExpr { kind: TypeExprKind::Tuple(vec![]), span: lo.to(hi) });
                }
                let first = self.type_expr()?;
                if self.at(&Tok::Comma) {
                    let mut tys = vec![first];
                    while self.eat(&Tok::Comma) {
                        tys.push(self.type_expr()?);
                    }
                    let hi = self.expect(&Tok::RParen, "`)`")?;
                    return Ok(TypeExpr { kind: TypeExprKind::Tuple(tys), span: lo.to(hi) });
                }
                let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
                let mut t = first;
                t.span = lo.to(hi);
                Ok(t)
            }
            Tok::LIdent(s) => {
                self.diags.error(lo, format!("type names are capitalized; did you mean `{}`?", capitalize(&s)));
                Err(())
            }
            _ => self.err("a type"),
        }
    }

    fn token_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span;
        let mut items = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::Str(s) => {
                    let sp = self.bump().span;
                    items.push(TokenDecl {
                        name: None,
                        literal: Some(Spanned::new(s.clone(), sp)),
                        ty: None,
                        pattern: Some(Spanned::new(PatternSrc::Literal(s), sp)),
                        convert: None,
                        span: sp,
                    });
                }
                Tok::UIdent(s) => {
                    let sp = self.bump().span;
                    let name = Spanned::new(s, sp);
                    let mut literal = None;
                    let mut pattern = None;
                    if let Tok::Str(l) = self.peek().clone() {
                        let lsp = self.bump().span;
                        literal = Some(Spanned::new(l.clone(), lsp));
                        pattern = Some(Spanned::new(PatternSrc::Literal(l), lsp));
                    }
                    let ty = if self.eat(&Tok::ColonColon) { Some(self.type_expr()?) } else { None };
                    let mut convert = None;
                    if self.eat(&Tok::Eq) {
                        if pattern.is_some() {
                            let sp = self.prev_span();
                            self.diags.error(sp, "token already has a literal; remove either the literal or the `= pattern`");
                        }
                        match self.peek().clone() {
                            Tok::Regex(r) => {
                                let rsp = self.bump().span;
                                pattern = Some(Spanned::new(PatternSrc::Regex(r), rsp));
                            }
                            Tok::Str(l) => {
                                let lsp = self.bump().span;
                                pattern = Some(Spanned::new(PatternSrc::Literal(l), lsp));
                            }
                            _ => return self.err("a regex `/.../` or a string literal"),
                        }
                        if self.eat(&Tok::FatArrow) {
                            convert = Some(self.lident("a conversion function name")?);
                        }
                    }
                    let span = sp.to(self.prev_span());
                    items.push(TokenDecl { name: Some(name), literal, ty, pattern, convert, span });
                }
                _ => break,
            }
        }
        if items.is_empty() {
            self.diags.error(kw, "`token` must be followed by at least one token name or literal");
            return Err(());
        }
        Ok(Decl::Tokens(items))
    }

    fn extern_decl(&mut self) -> PResult<Decl> {
        let kw = self.bump().span;
        let name = self.lident("a function name")?;
        self.expect(&Tok::ColonColon, "`::`")?;
        let mut tys = vec![self.type_expr()?];
        while self.eat(&Tok::Arrow) {
            tys.push(self.type_expr()?);
        }
        if tys.len() < 2 {
            let sp = tys[0].span;
            self.diags.error(sp, "an extern must be a function type such as `String -> Int`");
            return Err(());
        }
        let ret = tys.pop().unwrap();
        Ok(Decl::Extern(ExternDecl { name, params: tys, ret, span: kw.to(self.prev_span()) }))
    }

    fn rule_decl(&mut self, inline: bool) -> PResult<Decl> {
        let kw = self.bump().span; // rule
        let name = self.lident("a rule name (lowercase identifier)")?;
        if self.at(&Tok::LParen) {
            let sp = self.span();
            self.diags.error(sp, "user-defined parameterized rules are not supported yet");
            return Err(());
        }
        self.expect(&Tok::ColonColon, "`::` and the result type of the rule")?;
        let ty = self.type_expr()?;
        self.expect(&Tok::Eq, "`=`")?;
        let mut alts = Vec::new();
        let leading_bar = self.eat(&Tok::Bar);
        if !leading_bar && self.at_decl_start() {
            return self.err("an alternative");
        }
        alts.push(self.alt()?);
        while self.eat(&Tok::Bar) {
            alts.push(self.alt()?);
        }
        Ok(Decl::Rule(RuleDecl { name, inline, ty, alts, span: kw.to(self.prev_span()) }))
    }

    fn alt(&mut self) -> PResult<Alt> {
        let lo = self.span();
        let mut items = Vec::new();
        loop {
            match self.peek() {
                Tok::LIdent(_) | Tok::UIdent(_) | Tok::Str(_) | Tok::Kw(Kw::Error) => items.push(self.item()?),
                _ => break,
            }
        }
        let prec = if self.at(&Tok::Directive("prec".into())) {
            self.bump();
            match self.peek().clone() {
                Tok::UIdent(s) => {
                    let sp = self.bump().span;
                    Some(SymRef::Name(Spanned::new(s, sp)))
                }
                Tok::Str(s) => {
                    let sp = self.bump().span;
                    Some(SymRef::Literal(Spanned::new(s, sp)))
                }
                _ => return self.err("a token or precedence name after `%prec`"),
            }
        } else {
            None
        };
        if !self.at(&Tok::LBrace) {
            return self.err("a grammar symbol or an action `{ ... }`");
        }
        self.bump();
        let action = self.expr()?;
        self.expect(&Tok::RBrace, "`}` to close the action")?;
        Ok(Alt { items, prec, action, span: lo.to(self.prev_span()) })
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
        Ok(Item { binder, sym, span: lo.to(self.prev_span()) })
    }

    fn symbol(&mut self) -> PResult<Symbol> {
        match self.peek().clone() {
            Tok::Kw(Kw::Error) => {
                let sp = self.bump().span;
                Ok(Symbol { kind: SymbolKind::Error, span: sp })
            }
            Tok::UIdent(s) => {
                let sp = self.bump().span;
                Ok(Symbol { kind: SymbolKind::Terminal(s), span: sp })
            }
            Tok::Str(s) => {
                let sp = self.bump().span;
                Ok(Symbol { kind: SymbolKind::Literal(s), span: sp })
            }
            Tok::LIdent(s) => {
                let sp = self.bump().span;
                // Treat it as a rule application only when the name and `(` are adjacent.
                if self.at(&Tok::LParen) && self.span().lo == sp.hi {
                    self.bump();
                    let mut args = vec![self.symbol()?];
                    while self.eat(&Tok::Comma) {
                        args.push(self.symbol()?);
                    }
                    let hi = self.expect(&Tok::RParen, "`)`")?;
                    Ok(Symbol { kind: SymbolKind::Apply(Spanned::new(s, sp), args), span: sp.to(hi) })
                } else {
                    Ok(Symbol { kind: SymbolKind::Nonterminal(s), span: sp })
                }
            }
            _ => self.err("a grammar symbol"),
        }
    }


    // ---------- Expressions ----------
    //
    // Operators follow Haskell's fixities:
    //   infixr 2 ||    infixr 3 &&    infix 4 == /=    infixr 5 : ++
    // Application binds tighter than any operator, and `.field` tighter than application.
    // `let`, `if` and `case` may appear as an operand and extend as far right as possible.

    pub fn expr(&mut self) -> PResult<Expr> {
        self.infix(0)
    }

    fn op_info(&self) -> Option<(u8, bool)> {
        // (precedence, right-associative)
        Some(match self.peek() {
            Tok::OrOr => (2, true),
            Tok::AndAnd => (3, true),
            Tok::EqEq | Tok::NotEq => (4, false),
            Tok::Colon | Tok::PlusPlus => (5, true),
            _ => return None,
        })
    }

    fn infix(&mut self, min: u8) -> PResult<Expr> {
        let mut l = self.lexp()?;
        while let Some((prec, right)) = self.op_info() {
            if prec < min {
                break;
            }
            let op = self.bump();
            let r = self.infix(if right { prec } else { prec + 1 })?;
            let span = l.span.to(r.span);
            let kind = match op.tok {
                Tok::OrOr => ExprKind::Binary(BinOp::Or, Box::new(l), Box::new(r)),
                Tok::AndAnd => ExprKind::Binary(BinOp::And, Box::new(l), Box::new(r)),
                Tok::EqEq => ExprKind::Binary(BinOp::Eq, Box::new(l), Box::new(r)),
                Tok::NotEq => ExprKind::Binary(BinOp::Ne, Box::new(l), Box::new(r)),
                Tok::Colon => ExprKind::Cons(Box::new(l), Box::new(r)),
                _ => ExprKind::Append(Box::new(l), Box::new(r)),
            };
            l = Expr { kind, span };
            if !right && self.op_info().map(|(p, _)| p) == Some(prec) {
                let sp = self.span();
                self.diags.error(sp, format!("{} cannot be chained; add parentheses", self.peek().describe()));
                return Err(());
            }
        }
        Ok(l)
    }

    /// `let`, `if`, `case`, or an application.
    fn lexp(&mut self) -> PResult<Expr> {
        let lo = self.span();
        match self.peek() {
            Tok::Kw(Kw::Let) => {
                self.bump();
                let mut binds = Vec::new();
                if self.eat(&Tok::LBrace) {
                    while !self.at(&Tok::RBrace) {
                        binds.push(self.let_bind()?);
                        if !self.eat(&Tok::Semi) {
                            break;
                        }
                    }
                    self.expect(&Tok::RBrace, "`;` or `}`")?;
                    if binds.is_empty() {
                        let sp = self.prev_span();
                        self.diags.error(lo.to(sp), "`let { }` needs at least one binding");
                        return Err(());
                    }
                } else {
                    binds.push(self.let_bind()?);
                }
                self.expect(&Tok::Kw(Kw::In), "`in`")?;
                let mut body = self.expr()?;
                for (p, e) in binds.into_iter().rev() {
                    let span = lo.to(body.span);
                    body = Expr { kind: ExprKind::Let(p, Box::new(e), Box::new(body)), span };
                }
                Ok(body)
            }
            Tok::Kw(Kw::If) => {
                self.bump();
                let c = self.expr()?;
                self.expect(&Tok::Kw(Kw::Then), "`then`")?;
                let t = self.expr()?;
                self.expect(&Tok::Kw(Kw::Else), "`else` (every `if` needs an `else` branch)")?;
                let e = self.expr()?;
                let span = lo.to(e.span);
                Ok(Expr { kind: ExprKind::If(Box::new(c), Box::new(t), Box::new(e)), span })
            }
            Tok::Kw(Kw::Case) => {
                self.bump();
                let scrut = self.expr()?;
                self.expect(&Tok::Kw(Kw::Of), "`of`")?;
                self.expect(&Tok::LBrace, "`{` (alternatives are written `case e of { p -> e; ... }`)")?;
                let mut arms = Vec::new();
                while !self.at(&Tok::RBrace) {
                    let p = self.pattern()?;
                    self.expect(&Tok::Arrow, "`->`")?;
                    let e = self.expr()?;
                    arms.push((p, e));
                    if !self.eat(&Tok::Semi) {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RBrace, "`;` or `}`")?;
                if arms.is_empty() {
                    self.diags.error(lo.to(hi), "`case` needs at least one alternative");
                    return Err(());
                }
                Ok(Expr { kind: ExprKind::Case(Box::new(scrut), arms), span: lo.to(hi) })
            }
            _ => self.app_expr(),
        }
    }

    fn let_bind(&mut self) -> PResult<(Pat, Expr)> {
        let p = self.pattern()?;
        self.expect(&Tok::Eq, "`=`")?;
        let e = self.expr()?;
        Ok((p, e))
    }

    fn starts_atom(&self) -> bool {
        matches!(
            self.peek(),
            Tok::LIdent(_) | Tok::UIdent(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Dollar(_) | Tok::LParen | Tok::LBracket
        )
    }

    fn app_expr(&mut self) -> PResult<Expr> {
        let lo = self.span();
        match self.peek() {
            Tok::Kw(Kw::Not) => {
                self.bump();
                let e = self.postfix_expr()?;
                let span = lo.to(e.span);
                return Ok(Expr { kind: ExprKind::Not(Box::new(e)), span });
            }
            Tok::Kw(Kw::Error) => {
                self.bump();
                if !self.starts_atom() {
                    return self.err("a message after `error`");
                }
                let e = self.postfix_expr()?;
                let span = lo.to(e.span);
                return Ok(Expr { kind: ExprKind::Error(Box::new(e)), span });
            }
            _ => {}
        }
        let head = self.postfix_expr()?;
        if !self.starts_atom() {
            return Ok(head);
        }
        let mut args = Vec::new();
        while self.starts_atom() {
            args.push(self.postfix_expr()?);
        }
        let span = head.span.to(args.last().unwrap().span);
        match head.kind {
            ExprKind::Var(name) => Ok(Expr { kind: ExprKind::Call(Spanned::new(name, head.span), args), span }),
            ExprKind::Ctor(name, none) if none.is_empty() => Ok(Expr { kind: ExprKind::Ctor(name, args), span }),
            _ => {
                self.diags.error(head.span, "only functions and constructors can be applied to arguments");
                Err(())
            }
        }
    }

    fn postfix_expr(&mut self) -> PResult<Expr> {
        let mut e = self.atom()?;
        while self.eat(&Tok::Dot) {
            let f = self.lident("a field name after `.`")?;
            let span = e.span.to(f.span);
            e = Expr { kind: ExprKind::Field(Box::new(e), f), span };
        }
        Ok(e)
    }

    fn atom(&mut self) -> PResult<Expr> {
        let lo = self.span();
        let mk = |kind, span| Ok(Expr { kind, span });
        match self.peek().clone() {
            Tok::LIdent(s) => {
                self.bump();
                mk(ExprKind::Var(s), lo)
            }
            Tok::UIdent(s) => {
                self.bump();
                let name = Spanned::new(s, lo);
                if self.at(&Tok::LBrace) {
                    self.bump();
                    let mut fields = Vec::new();
                    while !self.at(&Tok::RBrace) {
                        let f = self.lident("a field name")?;
                        let e = if self.eat(&Tok::Eq) {
                            self.expr()?
                        } else {
                            // Punning: `C { x }` means `C { x = x }`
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
            Tok::Dollar(name) => {
                self.bump();
                if name != "loc" {
                    self.diags.error(lo, format!("unknown special variable `${}` (only `$loc` is available)", name));
                    return Err(());
                }
                // `$loc(x)`, with or without spaces. Write `($loc)` to pass `$loc` followed by `(x)`.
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
                if self.at(&Tok::RParen) {
                    let hi = self.bump().span;
                    return mk(ExprKind::Unit, lo.to(hi));
                }
                let first = self.expr()?;
                if self.at(&Tok::Comma) {
                    let mut es = vec![first];
                    while self.eat(&Tok::Comma) {
                        es.push(self.expr()?);
                    }
                    let hi = self.expect(&Tok::RParen, "`)`")?;
                    return mk(ExprKind::Tuple(es), lo.to(hi));
                }
                let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
                let mut e = first;
                e.span = lo.to(hi);
                Ok(e)
            }
            Tok::LBracket => {
                self.bump();
                let mut es = Vec::new();
                while !self.at(&Tok::RBracket) {
                    es.push(self.expr()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RBracket, "`,` or `]`")?;
                mk(ExprKind::List(es), lo.to(hi))
            }
            _ => self.err("an expression"),
        }
    }

    // ---------- Patterns ----------
    //
    //   pattern := cons ('|' cons)*        or-pattern
    //   cons    := app (':' cons)?
    //   app     := Ctor apat+ | apat
    //   apat    := x | x@apat | _ | Ctor | Ctor { f = p, ... } | literal | () | (p) | (p, ...) | [p, ...]

    fn pattern(&mut self) -> PResult<Pat> {
        let first = self.cons_pat()?;
        if !self.at(&Tok::Bar) {
            return Ok(first);
        }
        let mut ps = vec![first];
        while self.eat(&Tok::Bar) {
            ps.push(self.cons_pat()?);
        }
        let span = ps[0].span.to(ps.last().unwrap().span);
        Ok(Pat { kind: PatKind::Or(ps), span })
    }

    fn cons_pat(&mut self) -> PResult<Pat> {
        let l = self.app_pat()?;
        if self.eat(&Tok::Colon) {
            let r = self.cons_pat()?;
            let span = l.span.to(r.span);
            return Ok(Pat { kind: PatKind::Cons(Box::new(l), Box::new(r)), span });
        }
        Ok(l)
    }

    fn starts_pat_atom(&self) -> bool {
        matches!(
            self.peek(),
            Tok::Underscore | Tok::LIdent(_) | Tok::UIdent(_) | Tok::Int(_) | Tok::Str(_) | Tok::LParen | Tok::LBracket
        )
    }

    fn app_pat(&mut self) -> PResult<Pat> {
        if let (Tok::UIdent(s), next) = (self.peek().clone(), self.peek_at(1)) {
            if next != &Tok::LBrace {
                let sp = self.bump().span;
                let mut args = Vec::new();
                while self.starts_pat_atom() {
                    args.push(self.pat_atom()?);
                }
                let span = args.last().map(|a| sp.to(a.span)).unwrap_or(sp);
                return Ok(Pat { kind: PatKind::Ctor(Spanned::new(s, sp), args), span });
            }
        }
        self.pat_atom()
    }

    fn pat_atom(&mut self) -> PResult<Pat> {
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
                    let inner = self.pat_atom()?;
                    let span = lo.to(inner.span);
                    return mk(PatKind::As(Spanned::new(s, lo), Box::new(inner)), span);
                }
                mk(PatKind::Var(s), lo)
            }
            Tok::UIdent(s) => {
                self.bump();
                let name = Spanned::new(s, lo);
                if self.eat(&Tok::LBrace) {
                    let mut fields = Vec::new();
                    while !self.at(&Tok::RBrace) {
                        let f = self.lident("a field name")?;
                        let p = if self.eat(&Tok::Eq) {
                            self.pattern()?
                        } else {
                            Pat { kind: PatKind::Var(f.node.clone()), span: f.span }
                        };
                        fields.push((f, p));
                        if !self.eat(&Tok::Comma) {
                            break;
                        }
                    }
                    let hi = self.expect(&Tok::RBrace, "`,` or `}`")?;
                    return mk(PatKind::CtorRecord(name, fields), lo.to(hi));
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
            Tok::LParen => {
                self.bump();
                if self.at(&Tok::RParen) {
                    let hi = self.bump().span;
                    return mk(PatKind::Unit, lo.to(hi));
                }
                let first = self.pattern()?;
                if self.at(&Tok::Comma) {
                    let mut ps = vec![first];
                    while self.eat(&Tok::Comma) {
                        ps.push(self.pattern()?);
                    }
                    let hi = self.expect(&Tok::RParen, "`)`")?;
                    return mk(PatKind::Tuple(ps), lo.to(hi));
                }
                let hi = self.expect(&Tok::RParen, "`,` or `)`")?;
                let mut p = first;
                p.span = lo.to(hi);
                Ok(p)
            }
            Tok::LBracket => {
                self.bump();
                let mut ps = Vec::new();
                while !self.at(&Tok::RBracket) {
                    ps.push(self.pattern()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                let hi = self.expect(&Tok::RBracket, "`,` or `]`")?;
                mk(PatKind::List(ps), lo.to(hi))
            }
            _ => self.err("a pattern"),
        }
    }
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}
