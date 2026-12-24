//! `polypact run --cst`: the concrete syntax tree. While it is wanted, the values the actions leave
//! on the stack carry the tree of what they were computed from.
//!
//! The tree is of the grammar as written: an `#[inline]` rule has a node though the tables have
//! none, and what `list`, `option` and the like read is a list without their helpers. A group or a
//! standard rule such as `delimited` has no node: what it reads is where it is written.

use super::{json_loc, rt, Json, Loc, Model, Val, Value};
use crate::grammar::{GSym, ProdAction, SlotSrc, UserAction, T_ERROR};
use std::rc::Rc;

/// A value on the stack with its tree
pub(super) struct Node(pub Val, pub Rc<Tree>);

pub enum Tree {
    /// A terminal
    Token { kind: usize, loc: Loc },
    /// An alternative of a rule (both counted from 0) and what its symbols read
    Rule { rule: usize, alt: usize, children: Vec<Rc<Tree>>, loc: Loc },
    /// What `list(x)`, `x?` and the like read, separators included
    Items(Vec<Rc<Tree>>),
    /// What a group or a standard rule read, which goes into the tree around it
    Splice(Vec<Rc<Tree>>),
    /// A list being read: the one before, and what was added
    Partial(Option<Rc<Tree>>, Vec<Rc<Tree>>),
}

/// `ts` with the contents of `Splice`s in their place
fn spliced(ts: impl Iterator<Item = Rc<Tree>>) -> Vec<Rc<Tree>> {
    let mut out = Vec::new();
    for t in ts {
        match &*t {
            Tree::Splice(inner) => out.extend(inner.iter().cloned()),
            _ => out.push(t),
        }
    }
    out
}

impl Model {
    /// The tree of a production from those of the values of its symbols
    pub(super) fn tree(&self, p: usize, v: &[Value], l: &[Loc], loc: Loc) -> Rc<Tree> {
        let prod = &self.g.prods[p];
        let mut kids: Vec<Rc<Tree>> = prod
            .rhs
            .iter()
            .enumerate()
            .map(|(i, s)| match (v[i].downcast_ref::<Node>(), s) {
                (Some(n), _) => n.1.clone(),
                (None, GSym::T(t)) => {
                    let base = self.g.terminals[*t].guarded.map_or(*t, |(base, _)| base);
                    Rc::new(Tree::Token { kind: base, loc: l[i] })
                }
                // Inserted by a repair
                (None, GSym::N(_)) => Rc::new(Tree::Items(vec![])),
            })
            .collect();
        match &prod.action {
            ProdAction::User(ua) => self.alternative(ua, &kids, l, loc),
            ProdAction::Accept | ProdAction::Identity => kids.swap_remove(0),
            ProdAction::OptNone | ProdAction::ListEmpty | ProdAction::OptSome => Rc::new(Tree::Items(spliced(kids.into_iter()))),
            ProdAction::BuilderNil | ProdAction::BuilderSingle => Rc::new(Tree::Partial(None, spliced(kids.into_iter()))),
            ProdAction::BuilderCons { list, .. } => {
                let before = kids.remove(*list);
                Rc::new(Tree::Partial(Some(before), spliced(kids.into_iter())))
            }
            ProdAction::ListFreeze => {
                let mut rev = Vec::new();
                let mut at = &kids[0];
                while let Tree::Partial(before, added) = &**at {
                    rev.extend(added.iter().rev().cloned());
                    match before {
                        Some(b) => at = b,
                        None => break,
                    }
                }
                rev.reverse();
                Rc::new(Tree::Items(rev))
            }
        }
    }

    fn alternative(&self, ua: &UserAction, kids: &[Rc<Tree>], l: &[Loc], loc: Loc) -> Rc<Tree> {
        let children = ua.slots.iter().map(|s| match s {
            SlotSrc::Rhs(j) => kids[*j].clone(),
            SlotSrc::Inline(u) => self.alternative(u, kids, l, rt::range_loc(l, u.range.0, u.range.1, loc)),
        });
        let children = spliced(children);
        let rule = &self.c.rules[ua.rule];
        Rc::new(match rule.name.split_once('(') {
            _ if !rule.anonymous => Tree::Rule { rule: ua.rule, alt: ua.alt, children, loc },
            // Those that read a list or an option
            Some(("trailing_list" | "trailing_nonempty_list" | "ioption", _)) => Tree::Items(children),
            _ => Tree::Splice(children),
        })
    }

    fn token_text<'a>(&self, text: &'a str, loc: &Loc) -> &'a str {
        text.get(loc.start.offset..loc.end.offset).unwrap_or("")
    }

    /// `(rule n child ...)` with the number of the alternative; `"+"` for a token that is its own
    /// text, else `(NUM "12")`; `(missing expr)` for what a repair put in with `#[missing]`; and
    /// `[...]` for lists and options
    pub(super) fn tree_sexp(&self, t: &Tree, text: &str, out: &mut String) {
        let many = |ts: &[Rc<Tree>], sep: bool, out: &mut String| {
            for (i, t) in ts.iter().enumerate() {
                if sep || i > 0 {
                    out.push(' ');
                }
                self.tree_sexp(t, text, out);
            }
        };
        match t {
            Tree::Token { kind, loc } => {
                let s = self.token_text(text, loc);
                let literal = if *kind > T_ERROR { self.c.tokens[*kind - crate::grammar::FIRST_TOKEN].literal.as_deref() } else { None };
                if literal == Some(s) {
                    out.push_str(&rt::sexp_str(s));
                } else {
                    out.push_str(&format!("({} {})", self.g.terminals[*kind].name, rt::sexp_str(s)));
                }
            }
            Tree::Rule { rule, alt, children, .. } => {
                let name = &self.c.rules[*rule].name;
                if let Some(what) = name.strip_prefix("%missing ") {
                    out.push_str(&format!("(missing {})", what));
                    return;
                }
                let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                out.push_str(&format!("({} {}", if plain { name.clone() } else { rt::sexp_str(name) }, alt + 1));
                many(children, true, out);
                out.push(')');
            }
            Tree::Items(ts) | Tree::Splice(ts) | Tree::Partial(_, ts) => {
                out.push('[');
                many(ts, false, out);
                out.push(']');
            }
        }
    }

    /// Tokens as `polypact run --tokens --json` prints them, without their values; an alternative as
    /// `{"rule", "alternative", "children", "loc"}`; lists and options as arrays
    pub(super) fn tree_json(&self, t: &Tree, text: &str, locs: bool) -> Json {
        let many = |ts: &[Rc<Tree>]| Json::Array(ts.iter().map(|t| self.tree_json(t, text, locs)).collect());
        let (mut fields, loc) = match t {
            Tree::Token { kind, loc } => {
                (vec![("kind", Json::Str(self.g.terminals[*kind].name.clone())), ("text", Json::Str(self.token_text(text, loc).to_string()))], loc)
            }
            Tree::Rule { rule, alt, children, loc } => {
                let name = &self.c.rules[*rule].name;
                match name.strip_prefix("%missing ") {
                    Some(what) => (vec![("missing", Json::Str(what.to_string()))], loc),
                    None => (vec![("rule", Json::Str(name.clone())), ("alternative", Json::Int(*alt as i64 + 1)), ("children", many(children))], loc),
                }
            }
            Tree::Items(ts) | Tree::Splice(ts) | Tree::Partial(_, ts) => return many(ts),
        };
        if locs {
            fields.push(("loc", json_loc(loc)));
        }
        Json::obj(fields)
    }
}
