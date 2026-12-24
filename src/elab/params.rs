//! User-defined parameterized rules: `rule pair(X, Y) = | x=X "," y=Y { (x, y) }`.
//!
//! They are expanded before elaboration. Every distinct application, such as `pair(expr, ",")`,
//! becomes a rule of its own with that name: a copy of the parameterized rule with the arguments
//! in place of the parameters. Each copy is type-checked on its own, so a parameterized rule is
//! polymorphic in the types of its arguments, and the rest of polypact only sees ordinary rules.
//!
//! So are the standard rules of std.polypact, and the groups of an alternative, `(":" t=ty { t })`:
//! each becomes a rule named as it is written, `(":" ty)`. Equal groups are one rule, or they would
//! conflict with each other. A group is an `#[inline]` rule, so that it is as if the alternatives
//! were written out and brings no conflicts of its own; but not if its actions do more than compute
//! a value, since they would then run later than what is written after the group.
use super::Macro;
use crate::ast::{Alt, Annotation, Expr, ExprKind, Item, Name, RuleDecl, Spec, Symbol, SymbolKind};
use crate::span::{Span, Spanned};
use crate::diag::{Diagnostic, Diagnostics};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// More copies than this means the expansion does not terminate (`rule r(X) = | x=r(list(X)) ...`)
const MAX_INSTANCES: usize = 1000;

pub struct Expanded {
    /// The rules without parameters, then the copies in the order they were made
    pub rules: Vec<RuleDecl>,
    /// Parameterized rules by name, with their number of parameters
    pub params: HashMap<String, usize>,
}

/// The standard rule that the others use: not for specs, and not replaced by theirs
pub const STD_HELPER: &str = "trailing_nonempty_list_rev";

/// Where the spans of the standard rules start, after all files
const STD_BASE: usize = u32::MAX as usize / 2 + 1;

/// Whether something is in a standard rule: there is nothing to warn about
pub fn in_standard(sp: Span) -> bool {
    sp.lo as usize >= STD_BASE
}

/// The standard rules
fn standard() -> &'static HashMap<String, RuleDecl> {
    static RULES: OnceLock<HashMap<String, RuleDecl>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut diags = Diagnostics::new();
        let mut toks = crate::lexer::lex(include_str!("std.polypact"), &mut diags);
        for t in &mut toks {
            t.span = t.span.shift(STD_BASE);
        }
        let spec = crate::parser::parse_part(toks, &mut diags);
        assert!(!diags.has_errors(), "std.polypact: {:?}", diags);
        let rules = spec.unwrap().decls.into_iter().map(|d| match d {
            crate::ast::Decl::Rule(mut r) => {
                r.anonymous = true;
                (r.name.node.clone(), r)
            }
            _ => unreachable!("std.polypact has rules only"),
        });
        rules.collect()
    })
}

/// Whether `name` is a standard rule a spec may use
pub fn is_standard(name: &str) -> bool {
    name != STD_HELPER && standard().contains_key(name)
}

/// `impure`: the functions that do more than compute a value (`impure`)
pub fn expand<'a>(spec: &'a Spec, decls: &[&'a RuleDecl], impure: HashSet<String>, diags: &mut Diagnostics) -> Expanded {
    let mut templates: HashMap<String, &'a RuleDecl> = HashMap::new();
    for r in decls {
        if r.params.is_empty() {
            continue;
        }
        let mut seen: HashMap<&str, &Name> = HashMap::new();
        for p in &r.params {
            if let Some(prev) = seen.insert(p.node.as_str(), p) {
                diags.push(Diagnostic::error(p.span, format!("parameter `{}` is declared twice", p.node)).label(prev.span, "first declared here"));
            }
        }
        if Macro::from_name(&r.name.node).is_some() {
            diags.error(r.name.span, format!("`{}` is a built-in parameterized rule and cannot be redefined", r.name.node));
        }
        if r.name.node == STD_HELPER {
            diags.error(r.name.span, format!("`{}` is part of the standard rules and cannot be redefined", r.name.node));
        }
        // A second definition is reported when rules are declared
        templates.entry(r.name.node.clone()).or_insert(r);
    }
    for r in decls {
        if let Some(t) = templates.get(&r.name.node) {
            if !std::ptr::eq(*t, *r) {
                let (later, first) = if spec.position(t.name.span.lo) < spec.position(r.name.span.lo) { (r.name.span, t.name.span) } else { (t.name.span, r.name.span) };
                diags.push(Diagnostic::error(later, format!("rule `{}` is defined more than once", r.name.node)).label(first, "first defined here"));
            }
        }
    }
    let plain = decls.iter().filter(|r| r.params.is_empty()).map(|r| r.name.node.as_str()).collect();
    let tokens = spec.lexical().filter_map(|(_, d)| if let crate::ast::Decl::Tokens(ts) = d { Some(ts) } else { None }).flatten();
    let no_value = tokens.filter(|t| t.ty.is_none()).flat_map(|t| t.name.iter().chain(&t.literal)).map(|n| n.node.as_str()).collect();
    let mut x = Expander { templates, plain, impure, groups: HashMap::new(), group_names: HashMap::new(), site: None, made: HashSet::new(), used: HashSet::new(), out: Vec::new(), pending: Vec::new(), runaway: false, no_value, no_action: HashSet::new(), diags };
    let mut rules: Vec<RuleDecl> = Vec::new();
    for r in decls {
        if x.templates.contains_key(&r.name.node) {
            // Parameterized rules, and rules reported above as duplicates of one
            continue;
        }
        let mut r2 = (*r).clone();
        r2.alts = r.alts.iter().map(|a| x.alt(a, &HashMap::new())).collect();
        rules.push(r2);
    }
    // Copies are filled in breadth-first, so that a runaway expansion does not recurse deeply
    let mut k = 0;
    while k < x.pending.len() {
        let (i, sub) = (x.pending[k].0, std::mem::take(&mut x.pending[k].1));
        let t = x.pending[k].2;
        x.site = t.anonymous.then_some(x.out[i].span);
        let alts = t.alts.iter().map(|a| x.alt(a, &sub)).collect();
        x.out[i].alts = alts;
        k += 1;
    }
    let mut unused: Vec<&RuleDecl> = x.templates.values().filter(|t| !x.used.contains(&t.name.node) && !spec.imported(t.name.span)).copied().collect();
    unused.sort_by_key(|t| t.name.span.lo);
    for t in unused {
        x.diags.warning(t.name.span, format!("parameterized rule `{}` is never used", t.name.node));
    }
    let params = x.templates.iter().map(|(k, t)| (k.clone(), t.params.len())).collect();
    rules.append(&mut x.out);
    Expanded { rules, params }
}

struct Expander<'a, 'd> {
    templates: HashMap<String, &'a RuleDecl>,
    /// The rules without parameters, which replace standard ones too
    plain: HashSet<&'a str>,
    impure: HashSet<String>,
    /// The rule of each group, by its text without spans
    groups: HashMap<String, String>,
    /// How many groups have a name
    group_names: HashMap<String, usize>,
    /// In a standard rule: where it is used, which stands for its own places in messages
    site: Option<Span>,
    made: HashSet<String>,
    used: HashSet<String>,
    out: Vec<RuleDecl>,
    /// Copies whose alternatives are still to be made: index in `out`, the arguments and the
    /// parameterized rule
    pending: Vec<(usize, HashMap<String, Symbol>, &'a RuleDecl)>,
    runaway: bool,
    /// The tokens without a type, by name and by literal
    no_value: HashSet<&'a str>,
    /// Alternatives reported to need an action
    no_action: HashSet<Span>,
    diags: &'d mut Diagnostics,
}

/// Arguments nested deeper than this mean the same
const MAX_DEPTH: usize = 24;

fn depth(s: &Symbol) -> usize {
    match &s.kind {
        SymbolKind::Apply(_, args) => 1 + args.iter().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}

/// A symbol as written, e.g. `pair(expr, ",")`
pub fn show(s: &Symbol) -> String {
    match &s.kind {
        SymbolKind::Terminal(n) | SymbolKind::Nonterminal(n) => n.clone(),
        SymbolKind::Literal(l) => format!("{:?}", l),
        SymbolKind::Apply(n, args) => format!("{}({})", n.node, args.iter().map(show).collect::<Vec<_>>().join(", ")),
        SymbolKind::Group(alts) => {
            let alt = |a: &Alt| a.items.iter().map(|it| show(&it.sym)).collect::<Vec<_>>().join(" ");
            format!("({})", alts.iter().map(alt).collect::<Vec<_>>().join(" | "))
        }
        SymbolKind::Error => "error".into(),
    }
}

/// The longest name of a group: messages show it
const MAX_NAME: usize = 60;

/// The debug text of a tree, without its spans
fn without_spans(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    let mut quoted = false;
    while let Some(c) = rest.chars().next() {
        if !quoted && rest.starts_with("Span {") {
            rest = &rest[rest.find('}').unwrap() + 1..];
            continue;
        }
        let n = if quoted && c == '\\' { 1 + rest[1..].chars().next().map_or(0, char::len_utf8) } else { c.len_utf8() };
        quoted ^= c == '"';
        out.push_str(&rest[..n]);
        rest = &rest[n..];
    }
    out
}

/// Whether an expression may do more than compute a value: call one of `impure`, or `fail`
fn does_more(e: &Expr, impure: &HashSet<String>) -> bool {
    match &e.kind {
        ExprKind::Fail(..) => true,
        ExprKind::Call(f, _, _) if impure.contains(&f.node) => true,
        _ => super::expr::children(e).into_iter().any(|x| does_more(x, impure)),
    }
}

/// The functions whose calls may do more than compute a value: the operations of effects, reports,
/// `trace`, externs, and the functions that call one or `fail`
pub fn impure(spec: &Spec) -> HashSet<String> {
    use crate::ast::Decl;
    let mut out: HashSet<String> = ["error", "warning", "trace"].map(String::from).into();
    for d in &spec.decls {
        match d {
            Decl::Effect(e) => out.extend(e.ops.iter().map(|o| o.name.node.clone())),
            Decl::Extern(x) => {
                out.insert(x.name.node.clone());
            }
            _ => {}
        }
    }
    let funs: Vec<_> = spec.decls.iter().filter_map(|d| if let Decl::Fun(f) = d { Some(f) } else { None }).collect();
    loop {
        let more: Vec<String> = funs.iter().filter(|f| !out.contains(&f.name.node) && does_more(&f.body, &out)).map(|f| f.name.node.clone()).collect();
        if more.is_empty() {
            return out;
        }
        out.extend(more);
    }
}

impl<'a> Expander<'a, '_> {
    /// The parameterized rule an application is of: the spec's, else a standard one
    fn template(&self, name: &str) -> Option<&'a RuleDecl> {
        if name == STD_HELPER {
            return Some(&standard()[name]);
        }
        self.templates.get(name).copied().or_else(|| if self.plain.contains(name) { None } else { standard().get(name) })
    }

    fn group(&mut self, alts: &[Alt], span: Span, subst: &HashMap<String, Symbol>) -> Symbol {
        let span = self.site.unwrap_or(span);
        let alts: Vec<Alt> = alts.iter().map(|a| self.alt(a, subst)).collect();
        // A symbol in parentheses is that symbol
        if let [Alt { annotations, items, prec: None, implied: true, .. }] = &alts[..] {
            if let ([], [Item { sym, guard: None, .. }]) = (&annotations[..], &items[..]) {
                return Symbol { kind: sym.kind.clone(), span };
            }
        }
        let key = without_spans(&format!("{:?}", alts));
        let name = match self.groups.get(&key) {
            Some(n) => n.clone(),
            None => {
                let inline = !alts.iter().any(|a| does_more(&a.action, &self.impure));
                let mut name = show(&Symbol { kind: SymbolKind::Group(alts.clone()), span });
                if name.chars().count() > MAX_NAME {
                    name = name.chars().take(MAX_NAME - 4).chain("...)".chars()).collect();
                }
                let n = self.group_names.entry(name.clone()).or_default();
                *n += 1;
                if *n > 1 {
                    name = format!("{} #{}", name, n);
                }
                self.groups.insert(key, name.clone());
                self.out.push(RuleDecl { annotations: vec![], name: Spanned::new(name.clone(), span), params: vec![], inline, anonymous: true, alts, span });
                name
            }
        };
        Symbol { kind: SymbolKind::Nonterminal(name), span }
    }

    fn alt(&mut self, a: &Alt, subst: &HashMap<String, Symbol>) -> Alt {
        let mut a = a.clone();
        a.span = self.site.unwrap_or(a.span);
        a.items = a.items.iter().map(|it| Item { binder: it.binder.clone(), sym: self.sym(&it.sym, subst), guard: it.guard.clone(), span: it.span }).collect();
        if a.implied {
            self.imply(&mut a);
        }
        a
    }

    /// The action of an alternative without one: the value of its only symbol, or of the only one
    /// that has a value.
    fn imply(&mut self, a: &mut Alt) {
        let valued: Vec<usize> = (0..a.items.len()).filter(|&i| a.items.len() == 1 || self.has_value(&a.items[i].sym)).collect();
        // (The first one if there are several, so that the error is the only one)
        if let Some(&i) = valued.first() {
            let taken: Vec<String> = a.items.iter().filter_map(|it| Some(it.binder.as_ref()?.node.clone())).collect();
            let it = &mut a.items[i];
            let b = it.binder.get_or_insert_with(|| {
                let mut name = "x".to_string();
                while taken.contains(&name) {
                    name.push('_');
                }
                Spanned::new(name, it.span)
            });
            a.action = Expr { kind: ExprKind::Var(b.node.clone()), span: it.span };
        }
        if valued.len() == 1 {
            return;
        }
        // Once, not for each copy of a parameterized rule
        if self.no_action.insert(a.span) {
            let d = Diagnostic::error(a.span, "this alternative needs an action `-> ...`");
            self.diags.push(match valued.last() {
                None => d.note("none of its symbols has a value to pass on; write `-> ()` for no value"),
                Some(_) => valued.iter().fold(d, |d, &i| d.label(a.items[i].span, "this has a value")).note("only the value of a single symbol is passed on without one"),
            });
        }
    }

    /// Whether a symbol has a value: every one but a token without a type
    fn has_value(&self, s: &Symbol) -> bool {
        match &s.kind {
            SymbolKind::Terminal(n) | SymbolKind::Literal(n) => !self.no_value.contains(n.as_str()),
            _ => true,
        }
    }

    fn sym(&mut self, s: &Symbol, subst: &HashMap<String, Symbol>) -> Symbol {
        match &s.kind {
            SymbolKind::Group(alts) => self.group(alts, s.span, subst),
            SymbolKind::Terminal(n) | SymbolKind::Nonterminal(n) => match subst.get(n) {
                Some(arg) => arg.clone(),
                None => s.clone(),
            },
            SymbolKind::Apply(name, args) => {
                // Elaboration skips an uppercase application without another error
                if subst.contains_key(&name.node) {
                    self.diags.error(name.span, format!("parameter `{}` cannot be applied to arguments", name.node));
                    return s.clone();
                }
                if name.node.starts_with(|c: char| c.is_ascii_uppercase()) {
                    self.diags.error(name.span, format!("token `{}` cannot be applied to arguments", name.node));
                    return s.clone();
                }
                let args: Vec<Symbol> = args.iter().map(|a| self.sym(a, subst)).collect();
                let Some(t) = self.template(&name.node) else {
                    return Symbol { kind: SymbolKind::Apply(name.clone(), args), span: s.span };
                };
                self.used.insert(name.node.clone());
                if args.len() != t.params.len() {
                    self.diags.error(
                        s.span,
                        format!("`{}` takes {} argument{}, but {} {} given", name.node, t.params.len(), if t.params.len() == 1 { "" } else { "s" }, args.len(), if args.len() == 1 { "was" } else { "were" }),
                    );
                    return Symbol { kind: SymbolKind::Apply(name.clone(), args), span: s.span };
                }
                let inst = format!("{}({})", name.node, args.iter().map(show).collect::<Vec<_>>().join(", "));
                if !self.made.contains(&inst) {
                    if self.made.len() >= MAX_INSTANCES || args.iter().any(|a| depth(a) > MAX_DEPTH) {
                        if !self.runaway {
                            self.runaway = true;
                            self.diags.push(
                                Diagnostic::error(t.name.span, format!("expanding `{}` does not terminate", t.name.node))
                                    .note("a parameterized rule applies itself to ever larger arguments"),
                            );
                        }
                        // Left as an application, which elaboration skips without another error
                        return Symbol { kind: SymbolKind::Apply(name.clone(), args), span: s.span };
                    }
                    self.made.insert(inst.clone());
                    let sub: HashMap<String, Symbol> = t.params.iter().map(|p| p.node.clone()).zip(args).collect();
                    let mut annotations = t.annotations.clone();
                    if !t.inline && !t.anonymous && !annotations.iter().any(|a| a.name.node == "name") {
                        // Error messages call it after the parameterized rule
                        let text = crate::grammar::errors::humanize(&t.name.node);
                        annotations.push(Annotation { name: Spanned::new("name".into(), t.name.span), args: vec![Spanned::new(text, t.name.span)], cond: None, span: t.name.span });
                    }
                    self.pending.push((self.out.len(), sub, t));
                    // A standard rule has no place in the spec but where it is used
                    let (at, span) = if t.anonymous { (s.span, s.span) } else { (t.name.span, t.span) };
                    self.out.push(RuleDecl { annotations, name: Spanned::new(inst.clone(), at), params: vec![], inline: t.inline, anonymous: t.anonymous, alts: vec![], span });
                }
                Symbol { kind: SymbolKind::Nonterminal(inst), span: s.span }
            }
            _ => s.clone(),
        }
    }
}
