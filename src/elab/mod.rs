//! Semantic checking: name resolution, type checking, action type checking, static grammar checks, and lexer DFA construction.

#[cfg(test)]
mod checks_tests;
pub mod exhaust;
pub mod expr;
pub mod features;
mod desugar;
mod diagnostics;
pub mod effects;
mod funs;
pub mod locale;
pub mod params;
pub mod tail;
pub mod texpr;
pub mod types;

use crate::ast::{self, Assoc, CtorArgs, Decl, PatternSrc, SymRef, SymbolKind, TypeExpr, TypeExprKind};
use crate::diag::{Diagnostic, Diagnostics};
use crate::lexgen::{self, regex::Re, Dfa, PatternSpec};
use crate::span::Span;
use std::collections::{HashMap, HashSet};
use effects::{EffectInfo, GuardInfo, HandlerInfo};
use features::{FeatureInfo, When};
use texpr::TExpr;
use types::*;

// ---------------- Check results ----------------

#[derive(Debug, Clone)]
pub struct ExternInfo {
    pub name: String,
    pub params: Vec<Ty>,
    pub ret: Ty,
    pub span: Span,
}

/// `fn name(x: T, ...) -> R = body`
#[derive(Debug, Clone)]
pub struct FunInfo {
    pub name: String,
    /// Parameter names (bound as `VarRef::Local` in the body) and types
    pub params: Vec<(String, Ty)>,
    pub ret: Ty,
    pub body: TExpr,
    /// It reports (calls `error(...)`, `warning(...)`, `none(...)` or a function that reports):
    /// the targets give it the collector of the reports
    pub reports: bool,
    /// The body as a loop, if the function calls itself in tail position (set at the end of the
    /// elaboration)
    pub looped: Option<tail::Loop>,
    /// The function's name in the spec
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Convert {
    /// Use the lexeme itself as the value (`String`)
    Identity,
    Builtin(Builtin),
    Extern(usize),
    /// An expression, `Checked::token_values`
    Expr(usize),
}

#[derive(Debug, Clone)]
pub struct TokenInfo {
    /// Name like `NUM` (None for literal-only tokens)
    pub name: Option<String>,
    pub literal: Option<String>,
    /// Value type (`()` for tokens without a value)
    pub ty: Ty,
    pub has_value: bool,
    /// Lexical pattern (None means an external lexer supplies it)
    pub pattern: Option<Re>,
    pub pattern_is_literal: bool,
    pub convert: Option<Convert>,
    /// `#[when(...)]`: the configurations where the token exists
    pub when: Option<When>,
    /// A hidden token, which stands for the occurrences of a token with one guard: the guard
    /// (index into `Checked::guards`) and the token's name in the grammar, `IDENT (type_name)`.
    /// The lexer never produces it. Hidden tokens follow the declared ones.
    pub guarded: Option<(usize, String)>,
    pub span: Span,
}

impl TokenInfo {
    pub fn display(&self) -> String {
        if let Some((_, name)) = &self.guarded {
            return name.clone();
        }
        // A literal is how rules spell the token, so it is shown even when the token also has a name
        match (&self.name, &self.literal) {
            (_, Some(l)) => format!("{:?}", l),
            (Some(n), None) => n.clone(),
            _ => "?".into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SkipInfo {
    pub re: Re,
    /// `#[when(...)]`: the configurations where the pattern is skipped
    pub when: Option<When>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PrecSym {
    Token(usize),
    /// Precedence name that is not a token, like `UMINUS`
    Pseudo(String),
}

#[derive(Debug, Clone)]
pub struct PrecLevel {
    /// The `precedence` declaration it is in (an index of `prec_groups`): only the levels of one
    /// are compared
    pub group: usize,
    pub assoc: Assoc,
    pub syms: Vec<PrecSym>,
    pub span: Span,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Macro {
    Option,
    List,
    NonemptyList,
    SeparatedList,
    SeparatedNonemptyList,
}

impl Macro {
    pub fn from_name(s: &str) -> Option<Macro> {
        Some(match s {
            "option" => Macro::Option,
            "list" => Macro::List,
            "nonempty_list" => Macro::NonemptyList,
            "separated_list" => Macro::SeparatedList,
            "separated_nonempty_list" => Macro::SeparatedNonemptyList,
            _ => return None,
        })
    }
    pub fn arity(self) -> usize {
        match self {
            Macro::SeparatedList | Macro::SeparatedNonemptyList => 2,
            _ => 1,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Macro::Option => "option",
            Macro::List => "list",
            Macro::NonemptyList => "nonempty_list",
            Macro::SeparatedList => "separated_list",
            Macro::SeparatedNonemptyList => "separated_nonempty_list",
        }
    }
    /// Whether it derives the empty string
    pub fn nullable(self) -> bool {
        matches!(self, Macro::Option | Macro::List | Macro::SeparatedList)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sym {
    Token(usize),
    Rule(usize),
    /// `error` for error recovery
    Error,
    Apply(Macro, Vec<Sym>),
}

#[derive(Debug, Clone)]
pub struct ItemInfo {
    pub binder: Option<String>,
    pub sym: Sym,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub struct AltInfo {
    pub items: Vec<ItemInfo>,
    pub prec: Option<PrecSym>,
    /// `#[when(...)]`: the alternative exists only in configurations where this holds
    pub when: Option<When>,
    /// `#[prefer]`: with `#[glr]`, this alternative wins when the input can be read in several ways
    pub prefer: bool,
    pub action: TExpr,
    /// The effects the action performs (indexes into `Checked::effects`, sorted)
    pub effects: Vec<usize>,
    pub span: Span,
}

/// `#[missing = e]`: the value of `target` when a repair inserts it, computed by the action
/// of the hidden rule `rule` (named `#[missing] SYM`, with one empty alternative)
#[derive(Debug, Clone)]
pub struct MissingInfo {
    pub target: Sym,
    pub rule: usize,
}

#[derive(Debug, Clone)]
pub struct RuleInfo {
    pub name: String,
    /// `#[name = "..."]`: how syntax error messages refer to the rule
    pub display: Option<String>,
    /// `#[when(...)]`: the rule exists only in configurations where this holds
    pub when: Option<When>,
    pub inline: bool,
    /// A group of an alternative or a standard rule: messages show what is in it instead
    pub anonymous: bool,
    pub ty: Ty,
    pub alts: Vec<AltInfo>,
    /// `#[check(f)]` on a start rule: the function `f` (rule type -> `()`) run after a parse, whose
    /// reports are the parse's diagnostics
    pub check: Option<usize>,
    pub span: Span,
}

/// `test rule "input" = expr`
#[derive(Debug, Clone)]
pub struct TestInfo {
    /// A start rule
    pub rule: usize,
    pub input: String,
    /// The value of each feature (`#[features(...)]`; unset: the first value, or off)
    pub config: Vec<usize>,
    pub expect: TestExpectInfo,
    pub span: Span,
}

#[derive(Debug, Clone)]
pub enum TestExpectInfo {
    /// The value of the parse, compared structurally (constructors' locations are ignored)
    Value(TExpr),
    /// The parse fails; the first error's message contains the text, if given
    Fails(Option<String>),
}

/// What a lexer DFA accepting pattern stands for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LexTarget {
    Token(usize),
    Skip(usize),
}

#[derive(Debug, Clone)]
pub struct LexerInfo {
    pub dfa: Dfa,
    /// DFA accepting pattern number -> target
    pub targets: Vec<LexTarget>,
}

#[derive(Debug)]
pub struct Checked {
    pub name: String,
    pub types: TypeTable,
    pub syntax_error_type: TypeId,
    pub tokens: Vec<TokenInfo>,
    pub skips: Vec<SkipInfo>,
    /// The names of the `precedence` declarations that have one
    pub prec_groups: Vec<Option<ast::Name>>,
    pub precs: Vec<PrecLevel>,
    pub starts: Vec<usize>,
    pub externs: Vec<ExternInfo>,
    /// `fn` declarations; a function may call any other, and recursion is structural
    pub funs: Vec<FunInfo>,
    /// `effect` and `handler` declarations, in order
    pub effects: Vec<EffectInfo>,
    pub handlers: Vec<HandlerInfo>,
    /// The distinct guarded occurrences of tokens, in the order of the spec
    pub guards: Vec<GuardInfo>,
    /// The values of tokens (`Convert::Expr`); the text is their slot 0
    pub token_values: Vec<TExpr>,
    pub rules: Vec<RuleInfo>,
    /// `feature` declarations, in order
    pub features: Vec<FeatureInfo>,
    /// `#[glr]`: generate a GLR parser
    pub glr: bool,
    /// `#[expect(N)]`: the number of conflicts the grammar is declared to have
    pub expect: Option<(usize, Span)>,
    /// Where `#[glr]` is, if anywhere
    pub glr_span: Option<Span>,
    /// `#[repair]`: the recovering parsers try repairs by inserting and deleting tokens first
    pub repair: bool,
    /// `#[missing]` declarations: the values of symbols a repair may insert
    pub missing: Vec<MissingInfo>,
    /// `test` declarations, run by `polypact test`; the generated parsers ignore them
    pub tests: Vec<TestInfo>,
    /// One lexer per distinct set of tokens and skips that exist in some configuration; empty if
    /// there are no lexical patterns (an external lexer is used)
    pub lexers: Vec<LexerInfo>,
    /// Configuration number -> index into `lexers` (all 0 without `#[when]` on tokens and skips)
    pub lexer_by_config: Vec<usize>,
    /// Some token or skip has `#[when]`: the lexer depends on the features
    pub tokens_vary: bool,
    /// `diagnostic` declarations, in order (the same as the constructors of `Diagnostic`)
    pub diagnostics: Vec<DiagnosticInfo>,
    /// The built-in variant type `Diagnostic`, whose constructors are the `diagnostic`
    /// declarations, when the spec has some
    pub diagnostic_type: Option<TypeId>,
    /// `locale` declarations. If there are some, the messages of `fail(...)` and of reports are
    /// sources (see `locale`)
    pub locales: Vec<locale::LocaleInfo>,
    /// With locales, the messages of the spec's own
    pub templates: Vec<locale::Template>,
}

impl Checked {
    /// Whether the spec declares effects or guards terminals
    pub fn has_effects(&self) -> bool {
        !self.effects.is_empty() || !self.guards.is_empty()
    }
}

/// The level of a report: `error(...)`, `warning(...)` or `none(...)` (SARIF's levels; `note`
/// may come later)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Not reported
    None,
    Warning,
    Error,
}

impl Level {
    pub const ALL: [Level; 3] = [Level::None, Level::Warning, Level::Error];

    pub fn name(self) -> &'static str {
        match self {
            Level::None => "none",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }

    pub fn from_name(s: &str) -> Option<Level> {
        Level::ALL.into_iter().find(|l| l.name() == s)
    }
}

/// `diagnostic(CODE) Name(T, ...)` (the code is optional)
#[derive(Debug, Clone)]
pub struct DiagnosticInfo {
    /// The constructor's name (`DuplicateCase`)
    pub name: String,
    /// `PC0101`, if the declaration gives one
    pub code: Option<String>,
    /// The constructor's index in `Diagnostic`
    pub ctor: usize,
    pub span: Span,
    pub code_span: Span,
}

impl DiagnosticInfo {
    /// The name hosts and the command line use: `duplicate-case`
    pub fn kebab(&self) -> String {
        diagnostics::kebab_case(&self.name)
    }

    /// The field of `Levels`: `duplicate_case`
    pub fn field(&self) -> String {
        self.kebab().replace('-', "_")
    }
}

// ---------------- Checker ----------------

pub fn elaborate(spec: &ast::Spec, diags: &mut Diagnostics) -> Checked {
    let mut e = Elab {
        spec,
        diags,
        types: TypeTable::default(),
        syntax_error_type: TypeId(0),
        tokens: vec![],
        token_by_name: HashMap::new(),
        token_by_lit: HashMap::new(),
        skips: vec![],
        prec_groups: vec![],
        precs: vec![],
        prec_of: HashMap::new(),
        starts: vec![],
        externs: vec![],
        funs: vec![],
        effects: vec![],
        handlers: vec![],
        guards: vec![],
        raw_guards: vec![],
        token_values: vec![],
        first_guard: None,
        rules: vec![],
        rule_by_name: HashMap::new(),
        features: vec![],
        used_features: HashSet::new(),
        glr: None,
        repair: None,
        missing: vec![],
        tests: vec![],
        checks: vec![],
        diagnostics: vec![],
        diagnostic_type: None,
        locales: vec![],
        expect: None,
        prefers: vec![],
        error_uses: vec![],
        param_rules: HashMap::new(),
        lex_order: vec![],
        u: Unifier::default(),
        deferred: vec![],
    };
    e.run(spec);
    let mut templates = vec![];
    if !e.diags.has_errors() {
        e.desugar();
        if !e.locales.is_empty() {
            templates = e.message_sources();
        }
        for (i, f) in e.funs.iter_mut().enumerate() {
            f.looped = tail::analyze(i, f);
        }
    }
    let (lexers, lexer_by_config) = e.build_lexers();
    let tokens_vary = e.tokens.iter().any(|t| t.when.is_some()) || e.skips.iter().any(|s| s.when.is_some());
    Checked {
        name: spec.name.node.clone(),
        types: e.types,
        syntax_error_type: e.syntax_error_type,
        tokens: e.tokens,
        skips: e.skips,
        prec_groups: e.prec_groups,
        precs: e.precs,
        starts: e.starts,
        externs: e.externs,
        funs: e.funs,
        effects: e.effects,
        handlers: e.handlers,
        guards: e.guards,
        token_values: e.token_values,
        rules: e.rules,
        features: e.features,
        glr: e.glr.is_some(),
        expect: e.expect,
        glr_span: e.glr,
        repair: e.repair.is_some(),
        missing: e.missing,
        tests: e.tests,
        lexers,
        lexer_by_config,
        tokens_vary,
        diagnostics: e.diagnostics,
        diagnostic_type: e.diagnostic_type,
        locales: e.locales,
        templates,
    }
}

/// More productions than this by expanding `#[inline]` rules and groups are an error
const MAX_EXPANSION: usize = 50_000;

struct Elab<'d> {
    spec: &'d ast::Spec,
    diags: &'d mut Diagnostics,
    types: TypeTable,
    syntax_error_type: TypeId,
    tokens: Vec<TokenInfo>,
    token_by_name: HashMap<String, usize>,
    token_by_lit: HashMap<String, usize>,
    skips: Vec<SkipInfo>,
    prec_groups: Vec<Option<ast::Name>>,
    precs: Vec<PrecLevel>,
    /// Precedence name -> (level, location)
    prec_of: HashMap<PrecKey, (usize, Span)>,
    starts: Vec<usize>,
    externs: Vec<ExternInfo>,
    funs: Vec<FunInfo>,
    effects: Vec<EffectInfo>,
    handlers: Vec<HandlerInfo>,
    guards: Vec<GuardInfo>,
    token_values: Vec<TExpr>,
    /// Guards as written, until they become `guards`
    raw_guards: Vec<effects::RawGuard>,
    first_guard: Option<Span>,
    rules: Vec<RuleInfo>,
    rule_by_name: HashMap<String, usize>,
    features: Vec<FeatureInfo>,
    /// Features named in some `#[when]`
    used_features: HashSet<usize>,
    glr: Option<Span>,
    repair: Option<Span>,
    missing: Vec<MissingInfo>,
    tests: Vec<TestInfo>,
    /// `#[check(f)]` attributes: (rule, function name, attribute)
    checks: Vec<(usize, ast::Name, Span)>,
    diagnostics: Vec<DiagnosticInfo>,
    diagnostic_type: Option<TypeId>,
    locales: Vec<locale::LocaleInfo>,
    expect: Option<(usize, Span)>,
    /// `#[prefer]` attributes, checked once `#[glr]` is known
    prefers: Vec<Span>,
    /// Where `error` is used
    error_uses: Vec<Span>,
    /// Parameterized rules by name, with their number of parameters
    param_rules: HashMap<String, usize>,
    /// Lexical patterns in declaration order
    lex_order: Vec<LexTarget>,
    /// Type variables shared by all actions (rule result types are inferred)
    u: Unifier,
    /// Checks that need fully inferred types, run after all actions are checked
    deferred: Vec<expr::Deferred>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum PrecKey {
    Token(usize),
    Pseudo(String),
}

impl<'d> Elab<'d> {
    /// Whether something is from an imported file, where not everything needs to be used
    fn imported(&self, sp: Span) -> bool {
        self.spec.imported(sp)
    }

    fn run(&mut self, spec: &ast::Spec) {
        self.add_builtin_types();
        let diag_decls: Vec<&ast::DiagnosticDecl> = spec.decls.iter().filter_map(|d| if let Decl::Diagnostic(x) = d { Some(x) } else { None }).collect();
        self.declare_diagnostic_type(&diag_decls);
        // 1. Register type names (before bodies, for mutual recursion)
        let typedefs: Vec<&ast::TypeDef> = spec
            .decls
            .iter()
            .filter_map(|d| if let Decl::Data(t) = d { Some(t) } else { None })
            .collect();
        let mut ids = Vec::new();
        for td in &typedefs {
            ids.push(self.declare_type(td));
        }
        // 2. Type bodies, then the constructors of `Diagnostic`
        for (td, id) in typedefs.iter().zip(&ids) {
            if let Some(id) = id {
                self.define_type(td, *id);
            }
        }
        self.define_diagnostics(&diag_decls);
        // 3. extern
        for d in &spec.decls {
            if let Decl::Extern(x) = d {
                self.declare_extern(x);
            }
        }
        // Operations share the functions' namespace
        for d in &spec.decls {
            if let Decl::Effect(e) = d {
                self.declare_effect(e);
            }
        }
        // 3b. fn: signatures first (functions may call each other), then bodies
        let fun_decls: Vec<&ast::FunDecl> = spec.decls.iter().filter_map(|d| if let Decl::Fun(f) = d { Some(f) } else { None }).collect();
        let fun_ids = self.declare_funs(&fun_decls);
        self.define_funs(&fun_decls, &fun_ids);
        for d in &spec.decls {
            if let Decl::Handler(h) = d {
                self.declare_handler(h);
            }
        }
        // 4. Tokens and skips (preserving declaration order). Their attributes are read once the
        //    features are known.
        let mut lexical_attrs: Vec<(LexTarget, &Vec<ast::Annotation>)> = Vec::new();
        for d in &spec.decls {
            match d {
                Decl::Tokens(ts) => {
                    for t in ts {
                        let before = self.tokens.len();
                        self.declare_token(t);
                        if self.tokens.len() > before && !t.annotations.is_empty() {
                            lexical_attrs.push((LexTarget::Token(before), &t.annotations));
                        }
                    }
                }
                Decl::Skip(re, anns) => {
                    if let Some(r) = self.parse_regex(&re.node, re.span) {
                        self.skips.push(SkipInfo { re: r, when: None, span: re.span });
                        self.lex_order.push(LexTarget::Skip(self.skips.len() - 1));
                        if !anns.is_empty() {
                            lexical_attrs.push((LexTarget::Skip(self.skips.len() - 1), anns));
                        }
                    }
                }
                _ => {}
            }
        }
        // 5. Precedence
        for d in &spec.decls {
            if let Decl::Prec(name, levels, _) = d {
                if let Some(name) = name {
                    if let Some(prev) = self.prec_groups.iter().flatten().find(|p| p.node == name.node) {
                        let d = Diagnostic::error(name.span, format!("precedence `{}` is declared more than once", name.node));
                        self.diags.push(d.label(prev.span, "first declared here"));
                    }
                }
                let group = self.prec_groups.len();
                self.prec_groups.push(name.clone());
                levels.iter().for_each(|l| self.declare_prec(group, l));
            }
        }
        // 5b. Features
        for d in &spec.decls {
            if let Decl::Feature(f) = d {
                self.declare_feature(f);
            }
        }
        self.declare_locales(spec);
        for (t, anns) in lexical_attrs {
            let what = match t {
                LexTarget::Token(k) => format!("token `{}`", self.tokens[k].display()),
                LexTarget::Skip(_) => "this `skip`".to_string(),
            };
            let mut when = None;
            for a in anns {
                if a.name.node == "when" {
                    let w = self.when_attr(a, &when, &what);
                    when = w.or(when);
                } else {
                    self.diags.push(
                        Diagnostic::error(a.name.span, format!("unknown attribute `#[{}]` on a token or skip", a.name.node))
                            .note("tokens and skips take only `#[when(...)]`"),
                    );
                }
            }
            match t {
                LexTarget::Token(k) => self.tokens[k].when = when,
                LexTarget::Skip(k) => self.skips[k].when = when,
            }
        }
        // 5c. Parser kind
        for d in &spec.decls {
            match d {
                Decl::Glr(sp) => {
                    if self.glr.is_some() {
                        self.diags.error(*sp, "`#[glr]` is declared twice");
                    }
                    self.glr = Some(*sp);
                }
                Decl::Repair(sp) => {
                    if self.repair.is_some() {
                        self.diags.error(*sp, "`#[repair]` is declared twice");
                    }
                    self.repair = Some(*sp);
                }
                Decl::Expect(n, sp) => {
                    if self.expect.is_some() {
                        self.diags.error(*sp, "`#[expect]` is declared twice");
                    } else if *n < 0 {
                        self.diags.error(*sp, "the number of conflicts must not be negative");
                    } else {
                        self.expect = Some((*n as usize, *sp));
                    }
                }
                _ => {}
            }
        }
        // 6. Rule names and types
        let all_rules: Vec<&ast::RuleDecl> = spec.decls.iter().filter_map(|d| if let Decl::Rule(r) = d { Some(r) } else { None }).collect();
        let expanded = params::expand(spec, &all_rules, params::impure(spec), self.diags);
        self.param_rules = expanded.params;
        // `#[missing]` values are checked as hidden rules with one empty alternative
        let mut owned = expanded.rules;
        let mut missing_syms: Vec<(usize, &ast::Symbol, Span)> = Vec::new();
        let mut seen: HashMap<String, Span> = HashMap::new();
        for d in &spec.decls {
            if let Decl::Missing(sym, e, sp) = d {
                let name = format!("%missing {}", params::show(sym));
                if let Some(&first) = seen.get(&name) {
                    let msg = format!("`#[missing]` is given twice for `{}`", params::show(sym));
                    self.diags.push(Diagnostic::error(*sp, msg).label(first, "first given here"));
                    continue;
                }
                seen.insert(name.clone(), *sp);
                missing_syms.push((owned.len(), sym, *sp));
                let alt = ast::Alt { annotations: vec![], items: vec![], prec: None, action: e.clone(), implied: false, span: *sp };
                owned.push(ast::RuleDecl { annotations: vec![], name: crate::span::Spanned::new(name, sym.span), params: vec![], inline: false, anonymous: false, alts: vec![alt], span: *sp });
            }
        }
        let rule_decls: Vec<&ast::RuleDecl> = owned.iter().collect();
        let mut rule_ids = Vec::new();
        for r in &rule_decls {
            rule_ids.push(self.declare_rule(r));
        }
        for (k, sym, sp) in missing_syms {
            if let Some(id) = rule_ids[k] {
                self.declare_missing(sym, sp, id);
            }
        }
        // 7. start
        for d in &spec.decls {
            if let Decl::Start(names) = d {
                for n in names {
                    self.declare_start(n);
                }
            }
        }
        if self.starts.is_empty() {
            self.diags.push(Diagnostic::error(spec.name.span, "no start rule").note("declare one with `start <rule>`"));
        }
        // 8. Rule bodies and actions. Rules are checked callees first, so that the result
        //    types of the rules an action refers to are mostly known by then.
        for k in rule_order(&rule_decls) {
            if let Some(id) = rule_ids[k] {
                self.define_rule(rule_decls[k], id);
            }
        }
        for d in &spec.decls {
            if let Decl::Test(t) = d {
                self.declare_test(t);
            }
        }
        self.finish_inference();
        self.resolve_checks();
        self.report_effects();
        self.unused_diagnostics();
        self.infer_effects(spec);
        // Features no `#[when]` uses (each multiplies the number of tables for nothing)
        for d in &spec.decls {
            if let Decl::Feature(f) = d {
                if self.features.iter().position(|x| x.name == f.name.node).is_some_and(|i| !self.used_features.contains(&i)) && !spec.imported(f.name.span) {
                    self.diags.warning(f.name.span, format!("feature `{}` is never used in a `#[when]`", f.name.node));
                }
            }
        }
        match (self.repair, self.glr) {
            (Some(sp), Some(_)) => self.diags.push(
                Diagnostic::error(sp, "a GLR parser does not repair errors").note("remove `#[repair]`, or `#[glr]`"),
            ),
            (None, _) => {
                for d in &spec.decls {
                    if let Decl::Missing(_, _, sp) = d {
                        if spec.imported(*sp) {
                            continue;
                        }
                        self.diags.warning(*sp, "`#[missing]` has no effect without `#[repair]`");
                    }
                }
            }
            _ => {}
        }
        if self.glr.is_none() {
            for sp in std::mem::take(&mut self.prefers) {
                self.diags.warning(sp, "`#[prefer]` has no effect without `#[glr]`");
            }
        } else if let Some(&sp) = self.error_uses.first() {
            self.diags.push(
                Diagnostic::error(sp, "a GLR parser does not recover from errors").note("remove `error` from the grammar, or `#[glr]`"),
            );
        }
        // 9. Whole-grammar checks
        if !self.diags.has_errors() {
            self.hide_guarded();
            self.grammar_checks();
        }
    }

    fn add_builtin_types(&mut self) {
        let fields = vec![
            Field { name: "loc".into(), ty: Ty::Loc, span: Span::default() },
            Field { name: "message".into(), ty: Ty::String, span: Span::default() },
            Field { name: "expected".into(), ty: Ty::list(Ty::String), span: Span::default() },
            Field { name: "found".into(), ty: Ty::String, span: Span::default() },
        ];
        self.syntax_error_type = self.types.add(TypeDecl {
            name: SYNTAX_ERROR_TYPE.into(),
            span: Span::default(),
            kind: TypeKind::Record(fields),
            ctor: SYNTAX_ERROR_TYPE.into(),
            builtin: true,
        });
        self.types.record_ctors.insert(SYNTAX_ERROR_TYPE.into(), self.syntax_error_type);
    }

    // ---------- Types ----------

    fn declare_type(&mut self, td: &ast::TypeDef) -> Option<TypeId> {
        let name = &td.name.node;
        if PRIMITIVE_TYPES.contains(&name.as_str()) || TYPE_CONSTRUCTORS.contains(&name.as_str()) || name == SYNTAX_ERROR_TYPE {
            self.diags.error(td.name.span, format!("`{}` is a built-in type name and cannot be redefined", name));
            return None;
        }
        if name == DIAGNOSTIC_TYPE && self.diagnostic_type.is_some() {
            let d = Diagnostic::error(td.name.span, format!("`{}` is a built-in type in a spec that declares diagnostics", name))
                .note("its constructors are the `diagnostic` declarations");
            self.diags.push(d);
            return None;
        }
        if let Some(&prev) = self.types.by_name.get(name) {
            let d = Diagnostic::error(td.name.span, format!("type `{}` is defined more than once", name))
                .label(self.types.get(prev).span, "first defined here");
            self.diags.push(d);
            return None;
        }
        Some(self.types.add(TypeDecl { name: name.clone(), span: td.name.span, kind: TypeKind::Pending, ctor: String::new(), builtin: false }))
    }

    /// Check that a constructor name is new. Returns false (after reporting) if it is taken.
    fn claim_ctor(&mut self, name: &ast::Name) -> bool {
        let n = &name.node;
        if BUILTIN_CTORS.contains(&n.as_str()) {
            self.diags.error(name.span, format!("`{}` is a built-in constructor", n));
            return false;
        }
        let prev = if let Some(&(pt, pi)) = self.types.ctors.get(n) {
            Some(match &self.types.get(pt).kind {
                TypeKind::Variant(v) if pi < v.len() => v[pi].span,
                _ => self.types.get(pt).span,
            })
        } else {
            self.types.record_ctors.get(n).map(|&t| self.types.get(t).span)
        };
        if let Some(prev) = prev {
            let d = Diagnostic::error(name.span, format!("constructor `{}` is defined more than once", n))
                .label(prev, "first defined here")
                .note("constructor names must be unique in the whole specification");
            self.diags.push(d);
            return false;
        }
        true
    }

    fn define_type(&mut self, td: &ast::TypeDef, id: TypeId) {
        // `type T = { ... }`: a record type, whose values are built as `T { ... }`
        if let (true, [c]) = (td.record, td.ctors.as_slice()) {
            if let CtorArgs::Record(fs) = &c.args {
                if self.claim_ctor(&c.name) {
                    self.types.record_ctors.insert(c.name.node.clone(), id);
                }
                let fields = self.resolve_fields(fs);
                let d = &mut self.types.decls[id.0 as usize];
                d.kind = TypeKind::Record(fields);
                d.ctor = c.name.node.clone();
                return;
            }
        }
        let mut ctors = Vec::new();
        for c in &td.ctors {
            if !self.claim_ctor(&c.name) {
                continue;
            }
            let payload = match &c.args {
                CtorArgs::None => Payload::None,
                CtorArgs::Tuple(ts) => Payload::Tuple(ts.iter().map(|t| self.resolve_type(t)).collect()),
                CtorArgs::Record(fs) => Payload::Record(self.resolve_fields(fs)),
            };
            self.types.ctors.insert(c.name.node.clone(), (id, ctors.len()));
            ctors.push(Ctor { name: c.name.node.clone(), span: c.name.span, payload });
        }
        self.types.decls[id.0 as usize].kind = TypeKind::Variant(ctors);
    }

    fn resolve_fields(&mut self, fs: &[ast::FieldDef]) -> Vec<Field> {
        let mut out: Vec<Field> = Vec::new();
        for f in fs {
            if let Some(prev) = out.iter().find(|p| p.name == f.name.node) {
                let d = Diagnostic::error(f.name.span, format!("field `{}` is defined more than once", f.name.node)).label(prev.span, "first defined here");
                self.diags.push(d);
                continue;
            }
            let ty = self.resolve_type(&f.ty);
            out.push(Field { name: f.name.node.clone(), ty, span: f.name.span });
        }
        out
    }

    fn resolve_type(&mut self, t: &TypeExpr) -> Ty {
        resolve_type(&self.types, self.diags, t)
    }

    // ---------- extern ----------

    fn declare_extern(&mut self, x: &ast::ExternDecl) {
        let n = &x.name.node;
        if Builtin::from_name(n).is_some() {
            self.diags.error(x.name.span, format!("`{}` is a built-in function and cannot be redeclared", n));
            return;
        }
        if let Some(prev) = self.externs.iter().find(|e| &e.name == n) {
            let d = Diagnostic::error(x.name.span, format!("extern `{}` is declared more than once", n)).label(prev.span, "first declared here");
            self.diags.push(d);
            return;
        }
        let params = x.params.iter().map(|t| self.resolve_type(t)).collect();
        let ret = self.resolve_type(&x.ret);
        self.externs.push(ExternInfo { name: n.clone(), params, ret, span: x.name.span });
    }

    // ---------- Tokens ----------

    fn parse_regex(&mut self, src: &str, span: Span) -> Option<Re> {
        match lexgen::regex::parse(src) {
            Ok(r) if r.size() > lexgen::MAX_PATTERN => {
                self.diags.push(
                    Diagnostic::error(span, format!("this regex is too large: written out, it has more than {} parts", lexgen::MAX_PATTERN))
                        .note("a repetition `{n}` stands for n copies of what it repeats"),
                );
                None
            }
            Ok(r) => Some(r),
            Err(e) => {
                // Offset by the leading `/`
                let sp = span.sub(1 + e.lo, 1 + e.hi.max(e.lo + 1));
                self.diags.error(sp, format!("invalid regex: {}", e.msg));
                None
            }
        }
    }

    fn declare_token(&mut self, t: &ast::TokenDecl) {
        let idx = self.tokens.len();
        if let Some(n) = &t.name {
            if let Some(&prev) = self.token_by_name.get(&n.node) {
                let d = Diagnostic::error(n.span, format!("token `{}` is declared more than once", n.node)).label(self.tokens[prev].span, "first declared here");
                self.diags.push(d);
                return;
            }
        }
        if let Some(l) = &t.literal {
            if l.node.is_empty() {
                self.diags.error(l.span, "a token literal must not be empty");
                return;
            }
            if let Some(&prev) = self.token_by_lit.get(&l.node) {
                let d = Diagnostic::error(l.span, format!("token literal {:?} is declared more than once", l.node)).label(self.tokens[prev].span, "first declared here");
                self.diags.push(d);
                return;
            }
        }
        // Pattern
        let (pattern, is_lit) = match &t.pattern {
            None => (None, false),
            Some(p) if t.others.is_empty() => (self.token_pattern(p), matches!(p.node, PatternSrc::Literal(_))),
            // All spellings of a literal win over patterns, as the literal does
            Some(p) => (std::iter::once(p).chain(&t.others).map(|p| self.token_pattern(p)).collect::<Option<_>>().map(Re::Alt), true),
        };
        // Value type and conversion
        let (ty, has_value) = match &t.ty {
            Some(te) => (self.resolve_type(te), true),
            None => (Ty::Unit, false),
        };
        let convert = self.token_convert(t, &ty, has_value, pattern.is_some() || t.pattern.is_some());

        if let Some(n) = &t.name {
            self.token_by_name.insert(n.node.clone(), idx);
        }
        if let Some(l) = &t.literal {
            self.token_by_lit.insert(l.node.clone(), idx);
        }
        let has_pattern = pattern.is_some();
        self.tokens.push(TokenInfo {
            name: t.name.as_ref().map(|n| n.node.clone()),
            literal: t.literal.as_ref().map(|l| l.node.clone()),
            ty,
            has_value,
            pattern,
            pattern_is_literal: is_lit,
            convert,
            when: None,
            guarded: None,
            span: t.span,
        });
        if has_pattern {
            self.lex_order.push(LexTarget::Token(idx));
        }
    }

    /// `-> e` after a token's pattern. The conversions that need no code of their own are told
    /// apart here.
    fn token_value(&mut self, e: &ast::Expr, ty: &Ty) -> Convert {
        let is_text = |e: &ast::Expr| matches!(&e.kind, ast::ExprKind::Var(x) if x == "$text");
        if is_text(e) && *ty == Ty::String {
            return Convert::Identity;
        }
        if let ast::ExprKind::Call(f, args, kwargs) = &e.kind {
            if kwargs.is_empty() && matches!(&args[..], [a] if is_text(a)) {
                match (Builtin::from_name(&f.node), ty) {
                    (Some(b @ Builtin::IntOfString), Ty::Int) | (Some(b @ Builtin::FloatOfString), Ty::Float) => return Convert::Builtin(b),
                    _ => {}
                }
                if let Some(i) = self.externs.iter().position(|x| x.name == f.node && x.params == [Ty::String] && x.ret == *ty) {
                    return Convert::Extern(i);
                }
            }
        }
        let mut ck = expr::ExprChecker::new(&self.types, &self.externs, &self.funs, self.diags, &mut self.u, &mut self.deferred);
        ck.effects = &self.effects;
        ck.no_ops = Some(effects::NO_OPS_IN_TOKEN);
        let value = ck.check_action(e, ty, &[(Some("$text".to_string()), Ty::String)]);
        self.token_values.push(value);
        Convert::Expr(self.token_values.len() - 1)
    }

    fn token_pattern(&mut self, p: &crate::span::Spanned<PatternSrc>) -> Option<Re> {
        match &p.node {
            PatternSrc::Literal(s) => {
                if s.is_empty() {
                    self.diags.error(p.span, "a token literal must not be empty");
                }
                Some(Re::literal(s))
            }
            PatternSrc::Regex(r) => self.parse_regex(r, p.span),
        }
    }

    fn token_convert(&mut self, t: &ast::TokenDecl, ty: &Ty, has_value: bool, has_pattern: bool) -> Option<Convert> {
        if let Some(e) = &t.convert {
            if !has_value {
                let name = t.name.as_ref().map_or("NAME", |n| n.node.as_str());
                self.diags.error(
                    e.span,
                    format!("this token has no type, so it has no value; write its type in parentheses, e.g. `{}(string)`", name),
                );
                return None;
            }
            return Some(self.token_value(e, ty));
        }
        if !has_value || !has_pattern || ty.is_error() {
            return None;
        }
        match ty {
            Ty::String => Some(Convert::Identity),
            _ => {
                let span = t.ty.as_ref().map(|t| t.span).unwrap_or(t.span);
                let show = self.types.show(ty);
                let note = match ty {
                    Ty::Int => "write how it is made from the text, after the pattern: `-> parse_int($text)`".to_string(),
                    Ty::Float => "write how it is made from the text, after the pattern: `-> parse_float($text)`".to_string(),
                    _ => format!("write how it is made from the text, after the pattern: `-> f($text)`, where `f` is a function from `string` to `{}`", show),
                };
                let d = Diagnostic::error(span, format!("this token has a value of type `{}`, but nothing says which", show)).note(note);
                self.diags.push(d);
                None
            }
        }
    }

    fn lookup_token(&mut self, r: &SymRef) -> Option<usize> {
        match r {
            SymRef::Name(n) => self.token_by_name.get(&n.node).copied(),
            SymRef::Literal(l) => self.token_by_lit.get(&l.node).copied(),
        }
    }

    // ---------- Precedence ----------

    fn declare_prec(&mut self, group: usize, l: &ast::PrecLevel) {
        let level = self.precs.len();
        let mut out = Vec::new();
        for s in &l.syms {
            let (key, ps) = match self.lookup_token(s) {
                Some(t) => (PrecKey::Token(t), PrecSym::Token(t)),
                None => match s {
                    SymRef::Name(n) => (PrecKey::Pseudo(n.node.clone()), PrecSym::Pseudo(n.node.clone())),
                    SymRef::Literal(l) => {
                        self.diags.push(
                            Diagnostic::error(l.span, format!("{:?} is not a declared token", l.node)).note(format!("declare it with `token {:?}`", l.node)),
                        );
                        continue;
                    }
                },
            };
            if let Some(&(_, prev)) = self.prec_of.get(&key) {
                let d = Diagnostic::error(s.span(), format!("precedence of `{}` is declared more than once", s.display())).label(prev, "first declared here");
                self.diags.push(d);
                continue;
            }
            self.prec_of.insert(key, (level, s.span()));
            out.push(ps);
        }
        self.precs.push(PrecLevel { group, assoc: l.assoc, syms: out, span: l.span });
    }

    // ---------- Rules ----------

    fn declare_rule(&mut self, r: &ast::RuleDecl) -> Option<usize> {
        let n = &r.name.node;
        if Macro::from_name(n).is_some() {
            self.diags.error(r.name.span, format!("`{}` is a built-in parameterized rule and cannot be redefined", n));
            return None;
        }
        if n == params::STD_HELPER {
            self.diags.error(r.name.span, format!("`{}` is part of the standard rules and cannot be redefined", n));
            return None;
        }
        if let Some(&prev) = self.rule_by_name.get(n) {
            let d = Diagnostic::error(r.name.span, format!("rule `{}` is defined more than once", n)).label(self.rules[prev].span, "first defined here");
            self.diags.push(d);
            return None;
        }
        let ty = self.u.fresh();
        let id = self.rules.len();
        self.rule_by_name.insert(n.clone(), id);
        let (display, when) = self.rule_annotations(r);
        let id = self.rules.len();
        for a in r.annotations.iter().filter(|a| a.name.node == "check") {
            if let [f] = a.args.as_slice() {
                self.checks.push((id, f.clone(), a.span));
            }
        }
        self.rules.push(RuleInfo { name: n.clone(), display, when, inline: r.inline, anonymous: r.anonymous, ty, alts: vec![], check: None, span: r.name.span });
        Some(id)
    }

    fn declare_feature(&mut self, f: &ast::FeatureDecl) {
        if self.features.iter().any(|x| x.name == f.name.node) {
            self.diags.error(f.name.span, format!("feature `{}` is declared more than once", f.name.node));
            return;
        }
        let mut values: Vec<String> = Vec::new();
        for v in &f.values {
            if values.contains(&v.node) {
                self.diags.error(v.span, format!("`{}` is listed twice", v.node));
                return;
            }
            values.push(v.node.clone());
        }
        if values.len() == 1 {
            self.diags.push(
                Diagnostic::error(f.span, format!("feature `{}` has a single value", f.name.node))
                    .note(format!("a feature that is on or off is written `feature {}`", f.name.node)),
            );
            return;
        }
        let default = match &f.default {
            None => 0,
            Some(v) if values.is_empty() => {
                let d = Diagnostic::error(v.span, format!("feature `{}` is on or off and has no values", f.name.node));
                self.diags.push(d.note("it is off by default"));
                0
            }
            Some(v) => values.iter().position(|x| *x == v.node).unwrap_or_else(|| {
                let vals: Vec<String> = values.iter().map(|x| format!("`{}`", x)).collect();
                let d = Diagnostic::error(v.span, format!("`{}` is not a value of feature `{}`", v.node, f.name.node));
                self.diags.push(d.note(format!("its values are {}", vals.join(", "))));
                0
            }),
        };
        if default > 0 {
            values[..=default].rotate_right(1);
        }
        let info = FeatureInfo { name: f.name.node.clone(), values, default };
        let total: usize = self.features.iter().map(|x| x.arity()).product::<usize>() * info.arity();
        if total > features::MAX_CONFIGS {
            self.diags.push(
                Diagnostic::error(f.name.span, format!("too many configurations: the features allow {} combinations", total))
                    .note(format!("every combination gets its own parse table; at most {} are allowed", features::MAX_CONFIGS)),
            );
            return;
        }
        self.features.push(info);
    }

    /// Resolve the condition of a `#[when(...)]`.
    fn resolve_when(&mut self, c: &ast::Cond) -> Option<When> {
        match c {
            ast::Cond::Feature(n) => {
                let f = self.feature_index(n)?;
                if !self.features[f].is_bool() {
                    let first = self.features[f].listed()[0].to_string();
                    self.diags.push(
                        Diagnostic::error(n.span, format!("feature `{}` has values; compare it with one", n.node))
                            .note(format!("e.g. `#[when({} == {})]` or `#[when({} >= {})]`", n.node, first, n.node, first)),
                    );
                    return None;
                }
                Some(When::On(f))
            }
            ast::Cond::Compare(n, op, v) => {
                let f = self.feature_index(n)?;
                if self.features[f].is_bool() {
                    self.diags.push(
                        Diagnostic::error(n.span, format!("feature `{}` is on or off and has no values", n.node))
                            .note(format!("write `#[when({})]` or `#[when(!{})]`", n.node, n.node)),
                    );
                    return None;
                }
                let Some(i) = self.features[f].values.iter().position(|x| *x == v.node) else {
                    let vals: Vec<String> = self.features[f].listed().iter().map(|x| format!("`{}`", x)).collect();
                    self.diags.push(
                        Diagnostic::error(v.span, format!("`{}` is not a value of feature `{}`", v.node, n.node))
                            .note(format!("its values are {}", vals.join(", "))),
                    );
                    return None;
                };
                Some(When::compare(&self.features, f, *op, i))
            }
            ast::Cond::All(xs) | ast::Cond::Any(xs) => {
                let mut out = Vec::new();
                let mut ok = true;
                for x in xs {
                    match self.resolve_when(x) {
                        Some(w) => out.push(w),
                        None => ok = false,
                    }
                }
                if !ok {
                    return None;
                }
                Some(if matches!(c, ast::Cond::All(..)) { When::All(out) } else { When::Any(out) })
            }
            ast::Cond::Not(x) => self.resolve_when(x).map(|w| When::Not(Box::new(w))),
        }
    }

    fn feature_index(&mut self, n: &ast::Name) -> Option<usize> {
        match self.features.iter().position(|f| f.name == n.node) {
            Some(f) => {
                self.used_features.insert(f);
                Some(f)
            }
            None => {
                self.diags.push(
                    Diagnostic::error(n.span, format!("unknown feature `{}`", n.node))
                        .note(format!("declare it with `feature {}`", n.node)),
                );
                None
            }
        }
    }

    /// `#[when(...)]` among the attributes of a rule or an alternative
    fn when_attr(&mut self, a: &ast::Annotation, prev: &Option<When>, what: &str) -> Option<When> {
        if prev.is_some() {
            self.diags.push(
                Diagnostic::error(a.span, format!("{} already has a `#[when]`", what))
                    .note("combine the conditions with `&&` or `||`"),
            );
            return None;
        }
        let Some(c) = &a.cond else {
            self.diags.error(a.span, "`#[when]` needs a condition, e.g. `#[when(gnu)]`");
            return None;
        };
        if !a.args.is_empty() {
            self.diags.error(a.span, "`#[when]` takes a condition in parentheses, e.g. `#[when(gnu)]`");
            return None;
        }
        self.resolve_when(c)
    }

    fn unknown_attr(&mut self, a: &ast::Annotation, on_alt: bool) {
        let note = if on_alt {
            "an alternative takes `#[when(...)]` and `#[prefer]`"
        } else {
            "the attributes are `#[name = \"...\"]`, the rule's name in syntax error messages, `#[when(...)]` and, on a start rule, `#[check(f)]`"
        };
        self.diags.push(Diagnostic::error(a.name.span, format!("unknown attribute `#[{}]`", a.name.node)).note(note));
    }

    /// Check a rule's attributes and return its `#[name]` and `#[when]`.
    fn rule_annotations(&mut self, r: &ast::RuleDecl) -> (Option<String>, Option<When>) {
        let mut display: Option<String> = None;
        let mut when: Option<When> = None;
        for a in &r.annotations {
            match a.name.node.as_str() {
                "when" => {
                    let w = self.when_attr(a, &when, &format!("rule `{}`", r.name.node));
                    when = w.or(when);
                }
                "name" => {
                    if display.is_some() {
                        self.diags.error(a.span, format!("rule `{}` already has a `#[name]`", r.name.node));
                        continue;
                    }
                    let ([arg], None) = (a.args.as_slice(), &a.cond) else {
                        self.diags.error(a.span, "`#[name]` needs a string, e.g. `#[name = \"an expression\"]`");
                        continue;
                    };
                    if arg.node.trim().is_empty() {
                        self.diags.error(arg.span, "the name used in error messages must not be empty");
                        continue;
                    }
                    if r.inline {
                        self.diags.push(
                            crate::diag::Diagnostic::warning(a.span, "`#[name]` has no effect on an `#[inline]` rule")
                                .note("an `#[inline]` rule is expanded into the rules that use it, so error messages never name it"),
                        );
                    }
                    display = Some(arg.node.clone());
                }
                "prefer" => self.diags.push(
                    Diagnostic::error(a.span, "`#[prefer]` marks an alternative, not a rule").note("write it right after the alternative's `|`"),
                ),
                "check" => {}
                _ => self.unknown_attr(a, false),
            }
        }
        (display, when)
    }

    /// `#[missing = e]`: the hidden rule `id` gives the value of SYM
    fn declare_missing(&mut self, sym: &ast::Symbol, span: Span, id: usize) {
        let target = match &sym.kind {
            SymbolKind::Terminal(_) | SymbolKind::Literal(_) => match self.resolve_symbol(sym) {
                Some((Sym::Token(k), ty)) => {
                    if !self.tokens[k].has_value {
                        self.diags.push(
                            Diagnostic::warning(sym.span, format!("token `{}` carries no value, so it needs no `#[missing]`", self.tokens[k].display()))
                                .note("a repair inserts tokens without a value as they are"),
                        );
                        return;
                    }
                    (Sym::Token(k), ty)
                }
                _ => return,
            },
            SymbolKind::Nonterminal(n) => match self.rule_by_name.get(n) {
                Some(&r) if self.rules[r].inline => {
                    self.diags.error(sym.span, format!("`#[inline]` rule `{}` cannot be inserted by a repair", n));
                    return;
                }
                Some(&r) => (Sym::Rule(r), self.rules[r].ty.clone()),
                None => {
                    self.resolve_symbol(sym);
                    return;
                }
            },
            _ => {
                self.diags.error(sym.span, "`#[missing]` goes on a token or a rule, e.g. `#[missing = \"_\"]`");
                return;
            }
        };
        if let Some(prev) = self.missing.iter().find(|m| m.target == target.0) {
            let d = Diagnostic::error(span, format!("`#[missing]` is declared twice for `{}`", params::show(sym)))
                .label(self.rules[prev.rule].alts[0].span, "first declared here");
            self.diags.push(d);
            return;
        }
        let ty = self.rules[id].ty.clone();
        // The expected type flows into the value's expression; a mismatch is reported there
        self.u.unify(&ty, &target.1).ok();
        self.missing.push(MissingInfo { target: target.0, rule: id });
    }

    fn declare_start(&mut self, n: &ast::Name) {
        match self.rule_by_name.get(&n.node) {
            None => {
                let mut d = Diagnostic::error(n.span, format!("unknown rule `{}`", n.node));
                if self.param_rules.contains_key(&n.node) {
                    d = d.note("a parameterized rule cannot be a start rule; start with a rule that applies it");
                }
                self.diags.push(d);
            }
            Some(&id) => {
                if self.rules[id].inline {
                    self.diags.error(n.span, format!("`#[inline]` rule `{}` cannot be a start rule", n.node));
                } else if self.starts.contains(&id) {
                    self.diags.warning(n.span, format!("`{}` is already a start rule", n.node));
                } else {
                    self.starts.push(id);
                }
            }
        }
    }

    /// Resolve a symbol and return the type of its value.
    fn resolve_symbol(&mut self, s: &ast::Symbol) -> Option<(Sym, Ty)> {
        match &s.kind {
            SymbolKind::Terminal(n) => match self.token_by_name.get(n) {
                Some(&t) => Some((Sym::Token(t), self.tokens[t].ty.clone())),
                None => {
                    let mut d = Diagnostic::error(s.span, format!("unknown token `{}`", n));
                    if self.types.ctors.contains_key(n) {
                        d = d.note(format!("`{}` is a constructor; constructors belong in actions, after `->`", n));
                    } else {
                        d = d.note(format!("declare it with `token {}`", n));
                    }
                    self.diags.push(d);
                    None
                }
            },
            SymbolKind::Literal(l) => match self.token_by_lit.get(l) {
                Some(&t) => Some((Sym::Token(t), self.tokens[t].ty.clone())),
                None => {
                    self.diags.push(Diagnostic::error(s.span, format!("{:?} is not a declared token", l)).note(format!("declare it with `token {:?}`", l)));
                    None
                }
            },
            SymbolKind::Nonterminal(n) => match self.rule_by_name.get(n) {
                Some(&r) => Some((Sym::Rule(r), self.rules[r].ty.clone())),
                None => {
                    let mut d = Diagnostic::error(s.span, format!("unknown rule `{}`", n));
                    if Macro::from_name(n).is_some() || self.param_rules.contains_key(n) || params::is_standard(n) {
                        d = d.note(format!("`{}` is a parameterized rule; apply it like `{}(x)`", n, n));
                    }
                    self.diags.push(d);
                    None
                }
            },
            // Expanded, unless an error was reported there
            SymbolKind::Group(_) => None,
            SymbolKind::Error => {
                self.error_uses.push(s.span);
                Some((Sym::Error, Ty::Named(self.syntax_error_type)))
            }
            SymbolKind::Apply(name, args) => {
                let Some(m) = Macro::from_name(&name.node) else {
                    if self.param_rules.contains_key(&name.node) || name.node.starts_with(|c: char| c.is_ascii_uppercase()) {
                        // Already reported while expanding parameterized rules
                        return None;
                    }
                    let msg = if self.rule_by_name.contains_key(&name.node) {
                        format!("rule `{}` takes no parameters", name.node)
                    } else {
                        format!("unknown parameterized rule `{}`", name.node)
                    };
                    self.diags.error(name.span, msg);
                    return None;
                };
                if args.len() != m.arity() {
                    self.diags.error(s.span, format!("`{}` takes {} argument(s), but {} were given", m.name(), m.arity(), args.len()));
                    return None;
                }
                let mut rs = Vec::new();
                let mut tys = Vec::new();
                for a in args {
                    let (r, t) = self.resolve_symbol(a)?;
                    rs.push(r);
                    tys.push(t);
                }
                let elem = tys.last().unwrap().clone();
                let ty = match m {
                    Macro::Option => Ty::option(elem),
                    _ => Ty::list(elem),
                };
                Some((Sym::Apply(m, rs), ty))
            }
        }
    }

    fn define_rule(&mut self, r: &ast::RuleDecl, id: usize) {
        let rule_ty = self.rules[id].ty.clone();
        let mut alts = Vec::new();
        for alt in &r.alts {
            let mut items = Vec::new();
            let mut ok = true;
            let mut seen: HashMap<&str, Span> = HashMap::new();
            for it in &alt.items {
                if let Some(b) = &it.binder {
                    if let Some(prev) = seen.get(b.node.as_str()) {
                        let d = Diagnostic::error(b.span, format!("`{}` is bound more than once in this alternative", b.node)).label(*prev, "first bound here");
                        self.diags.push(d);
                        ok = false;
                    }
                    seen.insert(b.node.as_str(), b.span);
                }
                match self.resolve_symbol(&it.sym) {
                    Some((sym, ty)) => {
                        if let (Some(b), Sym::Token(t)) = (&it.binder, &sym) {
                            if !self.tokens[*t].has_value && !alt.implied && !params::in_standard(b.span) {
                                let d = Diagnostic::warning(b.span, format!("token `{}` carries no value; `{}` is always `()`", self.tokens[*t].display(), b.node))
                                    .note("give the token a type, e.g. `token NAME(string) = /.../`");
                                self.diags.push(d);
                            }
                        }
                        self.declare_guard(it, &sym, id, alts.len(), items.len());
                        items.push(ItemInfo { binder: it.binder.as_ref().map(|b| b.node.clone()), sym, ty, span: it.span })
                    }
                    None => ok = false,
                }
            }
            let mut when = None;
            let mut prefer = false;
            for a in &alt.annotations {
                if a.name.node == "when" {
                    let w = self.when_attr(a, &when, "this alternative");
                    when = w.or(when);
                } else if a.name.node == "name" {
                    self.diags.push(
                        Diagnostic::error(a.span, "`#[name]` names a rule, not an alternative")
                            .note("write it on the line before `rule`"),
                    );
                } else if a.name.node == "prefer" {
                    if !a.args.is_empty() || a.cond.is_some() {
                        self.diags.error(a.span, "`#[prefer]` takes no arguments");
                    } else if prefer {
                        self.diags.error(a.span, "this alternative already has `#[prefer]`");
                    }
                    prefer = true;
                    self.prefers.push(a.span);
                } else {
                    self.unknown_attr(a, true);
                }
            }
            let prec = alt.prec.as_ref().and_then(|p| {
                let key = match self.lookup_token(p) {
                    Some(t) => PrecKey::Token(t),
                    None => match p {
                        SymRef::Name(n) => PrecKey::Pseudo(n.node.clone()),
                        SymRef::Literal(_) => PrecKey::Pseudo(String::new()),
                    },
                };
                if !self.prec_of.contains_key(&key) {
                    self.diags.push(
                        Diagnostic::error(p.span(), format!("`{}` has no precedence", p.display())).note("declare it on a line of a `precedence` declaration, e.g. `left UMINUS`"),
                    );
                    return None;
                }
                Some(match key {
                    PrecKey::Token(t) => PrecSym::Token(t),
                    PrecKey::Pseudo(s) => PrecSym::Pseudo(s),
                })
            });
            if !ok {
                continue;
            }
            let slots: Vec<(Option<String>, Ty)> = items.iter().map(|i| (i.binder.clone(), i.ty.clone())).collect();
            let action = {
                let mut ck = expr::ExprChecker::new(&self.types, &self.externs, &self.funs, self.diags, &mut self.u, &mut self.deferred);
                ck.effects = &self.effects;
                ck.no_ops = r.name.node.starts_with('%').then_some(effects::NO_OPS_IN_MISSING);
                ck.check_action(&alt.action, &rule_ty, &slots)
            };
            // Warn about unused bindings (except `_x`)
            for it in &alt.items {
                if let Some(b) = &it.binder {
                    if !b.node.starts_with('_') && !expr::uses_var(&alt.action, &b.node) && !it.guard.as_ref().is_some_and(|g| expr::uses_var(g, &b.node)) {
                        self.diags.warning(b.span, format!("`{}` is bound but never used", b.node));
                    }
                }
            }
            alts.push(AltInfo { items, prec, when, prefer, action, effects: vec![], span: alt.span });
        }
        self.rules[id].alts = alts;
    }

    /// Resolve the inferred types of rules, binders and actions, then run the deferred checks.
    fn finish_inference(&mut self) {
        let had_errors = self.diags.has_errors();
        let mut any_unresolved = false;
        for r in 0..self.rules.len() {
            let ty = self.u.zonk(&self.rules[r].ty);
            if ty.has_var() && !had_errors {
                any_unresolved = true;
                let msg = format!("cannot infer the result type of rule `{}` (`{}`)", self.rules[r].name, self.types.show(&ty));
                let d = Diagnostic::error(self.rules[r].span, msg)
                    .note("its actions only produce values such as `[]` or `None`; give one a type, e.g. `let v: List<int> = [] in v`");
                self.diags.push(d);
            }
            self.rules[r].ty = ty;
        }
        for r in 0..self.rules.len() {
            let mut alts = std::mem::take(&mut self.rules[r].alts);
            for alt in &mut alts {
                for it in &mut alt.items {
                    it.ty = self.u.zonk(&it.ty);
                }
                // Report uninferrable expressions only when nothing else went wrong
                let mut reported = had_errors || any_unresolved;
                expr::zonk_expr(&self.u, &self.types, self.diags, &mut alt.action, &mut reported);
            }
            self.rules[r].alts = alts;
        }
        let mut tests = std::mem::take(&mut self.tests);
        for t in &mut tests {
            if let TestExpectInfo::Value(e) = &mut t.expect {
                let mut reported = had_errors || any_unresolved;
                expr::zonk_expr(&self.u, &self.types, self.diags, e, &mut reported);
            }
        }
        self.tests = tests;
        for f in 0..self.funs.len() {
            let mut reported = had_errors;
            let mut body = std::mem::replace(&mut self.funs[f].body, TExpr { kind: texpr::TExprKind::Unit, ty: Ty::Error, span: Span::default() });
            expr::zonk_expr(&self.u, &self.types, self.diags, &mut body, &mut reported);
            self.funs[f].body = body;
        }
        self.zonk_effects(had_errors || any_unresolved);
        for d in std::mem::take(&mut self.deferred) {
            expr::run_deferred(&self.types, &self.u, self.diags, d);
        }
    }

    /// `#[check(f)]`: the function takes the start rule's value and returns the diagnostics it
    /// finds.
    fn resolve_checks(&mut self) {
        for (rule, f, sp) in std::mem::take(&mut self.checks) {
            let r = &self.rules[rule];
            if !self.starts.contains(&rule) {
                let d = Diagnostic::error(sp, format!("`#[check]` applies to start rules, and `{}` is not one", r.name))
                    .note("the check runs on the value of a whole parse");
                self.diags.push(d);
                continue;
            }
            if r.check.is_some() {
                self.diags.error(sp, format!("rule `{}` already has a `#[check]`", r.name));
                continue;
            }
            let Some(k) = self.funs.iter().position(|x| x.name == f.node) else {
                self.diags.error(f.span, format!("unknown function `{}`", f.node));
                continue;
            };
            let fun = &self.funs[k];
            let ok = fun.params.len() == 1 && fun.params[0].1 == r.ty && fun.ret == Ty::Unit;
            if !ok {
                let msg = format!("`{}` must take the value of `{}` and return `()`: `fn {}(x: {}) -> ()`", f.node, r.name, f.node, self.types.show(&r.ty));
                let d = Diagnostic::error(f.span, msg).note("it reports what it finds with `error(...)`, `warning(...)` and `none(...)`");
                self.diags.push(d);
                continue;
            }
            self.rules[rule].check = Some(k);
        }
    }

    /// `test rule "input" = expr`: the rule must be a start rule, the value of its type.
    fn declare_test(&mut self, t: &ast::TestDecl) {
        let Some(&rule) = self.rule_by_name.get(&t.rule.node) else {
            self.diags.error(t.rule.span, format!("unknown rule `{}`", t.rule.node));
            return;
        };
        if !self.starts.contains(&rule) {
            let d = Diagnostic::error(t.rule.span, format!("`{}` is not a start rule", t.rule.node))
                .note("a test parses its input from a start rule; list the rule in `start`");
            self.diags.push(d);
            return;
        }
        let mut config = vec![0; self.features.len()];
        let mut ok = true;
        for (f, v) in &t.features {
            let Some(i) = self.features.iter().position(|x| x.name == f.node) else {
                self.diags.error(f.span, format!("unknown feature `{}`", f.node));
                ok = false;
                continue;
            };
            let fi = &self.features[i];
            match (fi.is_bool(), v) {
                (true, None) => config[i] = 1,
                (true, Some(v)) => {
                    self.diags.error(v.span, format!("`{}` is a boolean feature: write `{}` to turn it on", f.node, f.node));
                    ok = false;
                }
                (false, None) => {
                    let msg = format!("give feature `{}` a value: {}", f.node, fi.listed().join(" | "));
                    self.diags.error(f.span, msg);
                    ok = false;
                }
                (false, Some(v)) => match fi.values.iter().position(|x| *x == v.node) {
                    Some(k) => config[i] = k,
                    None => {
                        let msg = format!("feature `{}` has no value `{}`", f.node, v.node);
                        self.diags.push(Diagnostic::error(v.span, msg).note(format!("its values are {}", fi.listed().join(" | "))));
                        ok = false;
                    }
                },
            }
        }
        let expect = match &t.expect {
            ast::TestExpect::Value(e) => {
                let ty = self.rules[rule].ty.clone();
                let mut ck = expr::ExprChecker::new(&self.types, &self.externs, &self.funs, self.diags, &mut self.u, &mut self.deferred);
                ck.effects = &self.effects;
                ck.no_ops = Some(effects::NO_OPS_IN_TEST);
                ck.in_test = true;
                TestExpectInfo::Value(ck.check_action(e, &ty, &[]))
            }
            ast::TestExpect::Fails(m) => TestExpectInfo::Fails(m.as_ref().map(|m| m.node.clone())),
        };
        if ok {
            self.tests.push(TestInfo { rule, input: t.input.node.clone(), config, expect, span: t.span });
        }
    }

    // ---------- Whole grammar ----------

    fn grammar_checks(&mut self) {
        let n = self.rules.len();
        fn visit_syms(s: &Sym, f: &mut dyn FnMut(&Sym)) {
            f(s);
            if let Sym::Apply(_, args) = s {
                for a in args {
                    visit_syms(a, f);
                }
            }
        }

        // #[inline] recursion
        let mut cyclic_inline = vec![false; n];
        for (r, cyc) in cyclic_inline.iter_mut().enumerate() {
            if !self.rules[r].inline {
                continue;
            }
            let mut stack = vec![r];
            let mut seen = HashSet::new();
            let mut cyclic = false;
            while let Some(x) = stack.pop() {
                for alt in &self.rules[x].alts {
                    for it in &alt.items {
                        visit_syms(&it.sym, &mut |s| {
                            if let Sym::Rule(y) = s {
                                if *y == r {
                                    cyclic = true;
                                }
                                if self.rules[*y].inline && seen.insert(*y) {
                                    stack.push(*y);
                                }
                            }
                        });
                    }
                }
            }
            if cyclic {
                *cyc = true;
                let sp = self.rules[r].span;
                self.diags.error(sp, format!("`#[inline]` rule `{}` is recursive and cannot be expanded", self.rules[r].name));
            }
        }

        // How many productions expanding the `#[inline]` rules and groups makes
        fn count(rules: &[RuleInfo], r: usize, seen: &mut HashMap<usize, usize>) -> usize {
            if let Some(&n) = seen.get(&r) {
                return n;
            }
            let n = rules[r].alts.iter().map(|a| alternative(rules, a, seen)).fold(0, usize::saturating_add);
            seen.insert(r, n);
            n
        }
        fn alternative(rules: &[RuleInfo], a: &AltInfo, seen: &mut HashMap<usize, usize>) -> usize {
            let factor = |it: &ItemInfo, seen: &mut HashMap<usize, usize>| match it.sym {
                Sym::Rule(r) if rules[r].inline => count(rules, r, seen),
                _ => 1,
            };
            a.items.iter().map(|it| factor(it, seen)).fold(1, usize::saturating_mul)
        }
        if !cyclic_inline.contains(&true) {
            let mut seen = HashMap::new();
            let mut total: usize = 0;
            for a in self.rules.iter().filter(|r| !r.inline).flat_map(|r| &r.alts) {
                match alternative(&self.rules, a, &mut seen) {
                    1 => {}
                    n => total = total.saturating_add(n),
                }
                if total > MAX_EXPANSION {
                    self.diags.push(
                        Diagnostic::error(a.span, format!("expanding `#[inline]` rules and groups gives more than {} productions", MAX_EXPANSION))
                            .note(format!("each combination of their alternatives is one; this alternative has {}", alternative(&self.rules, a, &mut seen)))
                            .note("make some of them ordinary rules"),
                    );
                    break;
                }
            }
        }

        // Productivity (whether a finite terminal string can be derived)
        let mut productive = vec![false; n];
        fn sym_productive(s: &Sym, p: &[bool]) -> bool {
            match s {
                Sym::Token(_) | Sym::Error => true,
                Sym::Rule(r) => p[*r],
                Sym::Apply(m, args) => m.nullable() || args.iter().all(|a| sym_productive(a, p)),
            }
        }
        loop {
            let mut changed = false;
            for r in 0..n {
                if !productive[r] && self.rules[r].alts.iter().any(|a| a.items.iter().all(|i| sym_productive(&i.sym, &productive))) {
                    productive[r] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for r in 0..n {
            if !productive[r] && !cyclic_inline[r] {
                let sp = self.rules[r].span;
                self.diags.push(
                    Diagnostic::error(sp, format!("rule `{}` can never derive a finite input", self.rules[r].name))
                        .note("every alternative refers to itself (directly or indirectly) without a base case"),
                );
            }
        }

        // Reachability and unused tokens
        let mut reachable = vec![false; n];
        let mut used_tokens = vec![false; self.tokens.len()];
        let mut stack: Vec<usize> = self.starts.clone();
        for &s in &self.starts {
            reachable[s] = true;
        }
        while let Some(r) = stack.pop() {
            for alt in &self.rules[r].alts {
                for it in &alt.items {
                    visit_syms(&it.sym, &mut |s| match s {
                        Sym::Rule(y) if !reachable[*y] => {
                            reachable[*y] = true;
                            stack.push(*y);
                        }
                        Sym::Token(t) => used_tokens[*t] = true,
                        _ => {}
                    });
                }
            }
        }
        for (r, &reached) in reachable.iter().enumerate() {
            if !reached && !self.rules[r].anonymous && !self.imported(self.rules[r].span) {
                let sp = self.rules[r].span;
                if !self.rules[r].name.starts_with('%') {
                    self.diags.warning(sp, format!("rule `{}` is not reachable from any start rule", self.rules[r].name));
                }
            }
        }
        for (i, t) in self.tokens.iter().enumerate() {
            // A guarded occurrence uses its token
            let guarded = self.guards.iter().any(|g| g.token == i && used_tokens[g.hidden]);
            if !used_tokens[i] && !guarded && t.guarded.is_none() && !self.imported(t.span) {
                self.diags.warning(t.span, format!("token `{}` is never used in the grammar", t.display()));
            }
        }

        // Unused precedence names
        let mut used_pseudo = HashSet::new();
        for r in &self.rules {
            for a in &r.alts {
                if let Some(PrecSym::Pseudo(p)) = &a.prec {
                    used_pseudo.insert(p.clone());
                }
            }
        }
        for (key, (_, sp)) in &self.prec_of {
            if let PrecKey::Pseudo(p) = key {
                if !used_pseudo.contains(p) && !self.imported(*sp) {
                    self.diags.push(
                        Diagnostic::warning(*sp, format!("`{}` is neither a token nor used by any `#[prec]`", p)).note("is it a misspelled token name?"),
                    );
                }
            }
        }
    }

    // ---------- Lexer DFA ----------

    /// One lexer for each distinct set of patterns that exist together in some configuration
    fn build_lexers(&mut self) -> (Vec<LexerInfo>, Vec<usize>) {
        let configs = features::configs(&self.features);
        if self.lex_order.is_empty() || self.diags.has_errors() {
            return (vec![], vec![0; configs.len()]);
        }
        let mut ok = true;
        for t in self.lex_order.clone() {
            let (re, span) = match t {
                LexTarget::Token(k) => (self.tokens[k].pattern.as_ref().unwrap(), self.tokens[k].span),
                LexTarget::Skip(k) => (&self.skips[k].re, self.skips[k].span),
            };
            if re.nullable() {
                self.diags.error(span, "this pattern matches the empty string; the lexer would loop forever");
                ok = false;
            }
        }
        if !ok {
            return (vec![], vec![0; configs.len()]);
        }
        let when = |s: &Self, t: LexTarget| match t {
            LexTarget::Token(k) => s.tokens[k].when.clone(),
            LexTarget::Skip(k) => s.skips[k].when.clone(),
        };
        let mut lexers = Vec::new();
        let mut members: Vec<Vec<LexTarget>> = Vec::new();
        let mut by_config = Vec::new();
        for cfg in &configs {
            let set: Vec<LexTarget> = self.lex_order.iter().copied().filter(|&t| when(self, t).is_none_or(|w| w.eval(cfg))).collect();
            match members.iter().position(|m| *m == set) {
                Some(i) => by_config.push(i),
                None => {
                    by_config.push(lexers.len());
                    let Some(l) = self.build_lexer(&set) else { return (vec![], vec![0; configs.len()]) };
                    lexers.push(l);
                    members.push(set);
                }
            }
        }
        // Tokens without a pattern are never produced by the generated lexer
        for t in &self.tokens {
            if t.pattern.is_none() && t.guarded.is_none() {
                let d = Diagnostic::warning(t.span, format!("token `{}` has no pattern, so the generated lexer never produces it", t.display()))
                    .note("this is fine only if you feed tokens from an external lexer");
                self.diags.push(d);
            }
        }
        (lexers, by_config)
    }

    fn build_lexer(&mut self, set: &[LexTarget]) -> Option<LexerInfo> {
        let mut specs = Vec::new();
        for (i, t) in set.iter().enumerate() {
            let (re, is_lit) = match *t {
                LexTarget::Token(k) => (self.tokens[k].pattern.clone().unwrap(), self.tokens[k].pattern_is_literal),
                LexTarget::Skip(k) => (self.skips[k].re.clone(), false),
            };
            // On equal-length matches: literals first, then declaration order
            specs.push(PatternSpec { re, priority: if is_lit { 0 } else { 1 }, id: i });
        }
        let b = match lexgen::build(&specs) {
            Ok(b) => b,
            Err(lexgen::TooLarge) => {
                self.lexer_too_large(set, &specs);
                return None;
            }
        };
        let desc = |s: &Self, t: LexTarget| match t {
            LexTarget::Token(k) => (format!("token `{}`", s.tokens[k].display()), s.tokens[k].span),
            LexTarget::Skip(k) => ("this `skip` pattern".to_string(), s.skips[k].span),
        };
        for (loser, winner) in b.shadowed {
            let (ln, ls) = desc(self, set[loser]);
            let (wn, ws) = desc(self, set[winner]);
            let msg = match set[loser] {
                LexTarget::Token(_) => format!("{} can never be produced by the lexer", ln),
                LexTarget::Skip(_) => format!("{} never takes effect", ln),
            };
            let d = Diagnostic::warning(ls, msg)
                .label(ws, format!("every input it matches is taken by {}, which has higher priority", wn))
                .note("for the same match length, literal tokens win, then the token declared first");
            self.diags.push(d);
        }
        for k in b.splits {
            let (_, sp) = desc(self, set[k]);
            self.diags.push(
                Diagnostic::error(sp, "a match of this pattern may end inside a UTF-8 character")
                    .note("`\\xHH` above `\\x7F` is one byte of a character; write the character itself, `\\u{...}`, or `[^\\x00-\\x7F]` for any that is not ASCII"),
            );
        }
        Some(LexerInfo { dfa: b.dfa, targets: set.to_vec() })
    }

    /// Reports that a lexer has too many states: at a pattern that has too many on its own, or
    /// at the one with which the lexer gets too large.
    fn lexer_too_large(&mut self, set: &[LexTarget], specs: &[PatternSpec]) {
        let alone = (0..specs.len()).find(|&k| lexgen::build(&specs[k..k + 1]).is_err());
        let k = alone.unwrap_or_else(|| {
            // `build` fails for the first n patterns from some n on
            let (mut ok, mut bad) = (1, specs.len());
            while bad - ok > 1 {
                let mid = (ok + bad) / 2;
                if lexgen::build(&specs[..mid]).is_ok() {
                    ok = mid;
                } else {
                    bad = mid;
                }
            }
            bad - 1
        });
        let span = match set[k] {
            LexTarget::Token(k) => self.tokens[k].span,
            LexTarget::Skip(k) => self.skips[k].span,
        };
        let what = if alone.is_some() { "this pattern needs" } else { "with this pattern, the lexer needs" };
        self.diags.push(
            Diagnostic::error(span, format!("{} too many states (more than {})", what, lexgen::MAX_STATES))
                .note("a repetition `{n}` after something that may start at many places, as in `(a|b)*a(a|b){20}`, doubles them n times"),
        );
    }
}

/// Order in which to check rule bodies: a depth-first post-order over the rule references,
/// so that a rule is checked after the rules it uses (except within a cycle).
fn rule_order(rules: &[&ast::RuleDecl]) -> Vec<usize> {
    let index: HashMap<&str, usize> = rules.iter().enumerate().map(|(i, r)| (r.name.node.as_str(), i)).collect();
    fn refs<'a>(s: &'a ast::Symbol, out: &mut Vec<&'a str>) {
        match &s.kind {
            SymbolKind::Nonterminal(n) => out.push(n),
            SymbolKind::Apply(_, args) => args.iter().for_each(|a| refs(a, out)),
            _ => {}
        }
    }
    fn visit(i: usize, rules: &[&ast::RuleDecl], index: &HashMap<&str, usize>, seen: &mut Vec<bool>, out: &mut Vec<usize>) {
        if seen[i] {
            return;
        }
        seen[i] = true;
        let mut names = Vec::new();
        for alt in &rules[i].alts {
            for it in &alt.items {
                refs(&it.sym, &mut names);
            }
        }
        for n in names {
            if let Some(&j) = index.get(n) {
                visit(j, rules, index, seen, out);
            }
        }
        out.push(i);
    }
    let mut seen = vec![false; rules.len()];
    let mut out = Vec::new();
    for i in 0..rules.len() {
        visit(i, rules, &index, &mut seen, &mut out);
    }
    out
}

/// Resolve a written type.
pub fn resolve_type(types: &TypeTable, diags: &mut Diagnostics, t: &TypeExpr) -> Ty {
    match &t.kind {
        TypeExprKind::Name(n) => match n.as_str() {
            "int" => Ty::Int,
            "float" => Ty::Float,
            "bool" => Ty::Bool,
            "string" => Ty::String,
            "loc" => Ty::Loc,
            "List" | "Option" => {
                diags.error(t.span, format!("`{}` needs an element type, e.g. `{}<int>`", n, n));
                Ty::Error
            }
            "Map" => {
                diags.error(t.span, "`Map` needs a key and a value type, e.g. `Map<string, int>`");
                Ty::Error
            }
            _ => match types.by_name.get(n) {
                Some(&id) => Ty::Named(id),
                None => {
                    let mut d = Diagnostic::error(t.span, format!("unknown type `{}`", n));
                    let lower = n.to_lowercase();
                    if PRIMITIVE_TYPES.contains(&lower.as_str()) {
                        d = d.note(format!("built-in types are lowercase: `{}`", lower));
                    } else if n == "Maybe" {
                        d = d.note("optional types are written `Option<T>`");
                    } else if n == "Unit" || n == "unit" {
                        d = d.note("the unit type is written `()`");
                    } else if let Some(c) = types.by_name.keys().find(|k| k.to_lowercase() == lower) {
                        d = d.note(format!("did you mean `{}`?", c));
                    }
                    diags.push(d);
                    Ty::Error
                }
            },
        },
        TypeExprKind::App(head, args) => {
            let tys: Vec<Ty> = args.iter().map(|a| resolve_type(types, diags, a)).collect();
            match head.node.as_str() {
                "List" | "Option" if tys.len() != 1 => {
                    diags.error(t.span, format!("`{}` takes exactly one type argument", head.node));
                    Ty::Error
                }
                "List" => Ty::list(tys.into_iter().next().unwrap()),
                "Option" => Ty::option(tys.into_iter().next().unwrap()),
                "Map" if tys.len() != 2 => {
                    diags.error(t.span, "`Map` takes two type arguments, the key and the value: `Map<string, int>`");
                    Ty::Error
                }
                "Map" => {
                    let mut it = tys.into_iter();
                    let (k, v) = (it.next().unwrap(), it.next().unwrap());
                    if !is_map_key(types, &k) {
                        diags.push(
                            Diagnostic::error(args[0].span, format!("`{}` cannot be the key type of a `Map`", types.show(&k)))
                                .note("keys are int, string, bool or enum values"),
                        );
                    }
                    Ty::Map(Box::new(k), Box::new(v))
                }
                other => {
                    diags.error(head.span, format!("`{}` takes no type arguments (only `List`, `Option` and `Map` do)", other));
                    Ty::Error
                }
            }
        }
        TypeExprKind::Tuple(ts) if ts.is_empty() => Ty::Unit,
        TypeExprKind::Tuple(ts) => {
            check_tuple_size(ts.len(), t.span, diags);
            Ty::Tuple(ts.iter().map(|t| resolve_type(types, diags, t)).collect())
        }
    }
}

/// The widest tuple: Rust has no `Debug` and `PartialEq` for wider ones.
const MAX_TUPLE: usize = 12;

fn check_tuple_size(n: usize, span: Span, diags: &mut Diagnostics) {
    if n > MAX_TUPLE {
        diags.push(Diagnostic::error(span, format!("a tuple has at most {} elements, this one has {}", MAX_TUPLE, n)).note("declare a record type for them"));
    }
}
