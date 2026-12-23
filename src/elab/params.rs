//! User-defined parameterized rules: `rule pair(X, Y) = | x=X "," y=Y { (x, y) }`.
//!
//! They are expanded before elaboration. Every distinct application, such as `pair(expr, ",")`,
//! becomes a rule of its own with that name: a copy of the parameterized rule with the arguments
//! in place of the parameters. Each copy is type-checked on its own, so a parameterized rule is
//! polymorphic in the types of its arguments, and the rest of polyacc only sees ordinary rules.

use crate::ast::{Annotation, Item, Name, RuleDecl, Symbol, SymbolKind};
use crate::span::Spanned;
use crate::diag::{Diagnostic, Diagnostics};
use std::collections::{HashMap, HashSet};

/// More copies than this means the expansion does not terminate (`rule r(X) = | x=r(list(X)) ...`)
const MAX_INSTANCES: usize = 1000;

pub struct Expanded {
    /// The rules without parameters, then the copies in the order they were made
    pub rules: Vec<RuleDecl>,
    /// Parameterized rules by name, with their number of parameters
    pub params: HashMap<String, usize>,
}

pub fn expand(decls: &[&RuleDecl], diags: &mut Diagnostics) -> Expanded {
    let mut templates: HashMap<String, &RuleDecl> = HashMap::new();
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
        // A second definition is reported when rules are declared
        templates.entry(r.name.node.clone()).or_insert(r);
    }
    for r in decls {
        if let Some(t) = templates.get(&r.name.node) {
            if !std::ptr::eq(*t, *r) {
                let (later, first) = if t.name.span.lo < r.name.span.lo { (r.name.span, t.name.span) } else { (t.name.span, r.name.span) };
                diags.push(Diagnostic::error(later, format!("rule `{}` is defined more than once", r.name.node)).label(first, "first defined here"));
            }
        }
    }
    let mut x = Expander { templates, made: HashSet::new(), used: HashSet::new(), out: Vec::new(), pending: Vec::new(), runaway: false, diags };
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
        let (i, sub) = std::mem::take(&mut x.pending[k]);
        let t = x.templates[&x.out[i].name.node[..x.out[i].name.node.find('(').unwrap()]];
        let alts = t.alts.iter().map(|a| x.alt(a, &sub)).collect();
        x.out[i].alts = alts;
        k += 1;
    }
    let mut unused: Vec<&RuleDecl> = x.templates.values().filter(|t| !x.used.contains(&t.name.node)).copied().collect();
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
    made: HashSet<String>,
    used: HashSet<String>,
    out: Vec<RuleDecl>,
    /// Copies whose alternatives are still to be made: index in `out`, and the arguments
    pending: Vec<(usize, HashMap<String, Symbol>)>,
    runaway: bool,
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
        SymbolKind::Error => "error".into(),
    }
}

impl Expander<'_, '_> {
    fn alt(&mut self, a: &crate::ast::Alt, subst: &HashMap<String, Symbol>) -> crate::ast::Alt {
        let mut a = a.clone();
        a.items = a.items.iter().map(|it| Item { binder: it.binder.clone(), sym: self.sym(&it.sym, subst), guard: it.guard.clone(), span: it.span }).collect();
        a
    }

    fn sym(&mut self, s: &Symbol, subst: &HashMap<String, Symbol>) -> Symbol {
        match &s.kind {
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
                let Some(&t) = self.templates.get(&name.node) else {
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
                    if !t.inline && !annotations.iter().any(|a| a.name.node == "name") {
                        // Error messages call it after the parameterized rule
                        let text = crate::grammar::errors::humanize(&t.name.node);
                        annotations.push(Annotation { name: Spanned::new("name".into(), t.name.span), args: vec![Spanned::new(text, t.name.span)], cond: None, span: t.name.span });
                    }
                    self.pending.push((self.out.len(), sub));
                    self.out.push(RuleDecl { annotations, name: Spanned::new(inst.clone(), t.name.span), params: vec![], inline: t.inline, alts: vec![], span: t.span });
                }
                Symbol { kind: SymbolKind::Nonterminal(inst), span: s.span }
            }
            _ => s.clone(),
        }
    }
}
