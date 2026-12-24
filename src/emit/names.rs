//! The public names of generated code: one namer for all targets, which says what is named and in
//! which order; a `Style` for each target says what it is called and which names it must stay away
//! from. If a name is taken, it gets a `_` at its end, until it is free.
//!
//! `locals` gives the variables of one function their names.

use crate::elab::types::{Field, Payload, Ty, TypeDecl, TypeKind};
use crate::elab::Checked;
use crate::grammar::Grammar;
use super::nest::{Place, Plan};
use crate::ir::code::{Fun, VarId};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A variant type whose constructors have no arguments
    Enum,
    Variant,
    Record,
}

/// Something to be named. Names that are given (`ty`, `ctor`) are those it has already got
#[derive(Clone, Copy, Debug)]
pub enum What<'a> {
    /// The constant of a token's kind, by its identifier (`NUM`, `PLUS`, see `terminal_idents`)
    Terminal(&'a str),
    /// A type, by its name in the spec
    Type(&'a str),
    /// Another definition that belongs to a type: one of `Style::type_parts`
    TypePart { ty: &'a str, spec: &'a str, part: &'static str },
    Ctor { ty: &'a str, spec_ty: &'a str, name: &'a str, kind: Kind },
    /// Another definition for a constructor, or for a record: one of `Style::ctor_parts`
    CtorPart { ctor: &'a str, spec_ty: &'a str, name: &'a str, part: &'static str },
    /// The struct of the feature settings
    Features,
    FeatureField(&'a str),
    /// The type of an enumerated feature
    Feature(&'a str),
    FeatureValue { ty: &'a str, feature: &'a str, value: &'a str },
    /// The struct of the handlers' states
    States,
    /// Its field for a handler
    State(&'a str),
    /// A `fn` of the spec
    Fun(&'a str),
    Extern(&'a str),
    /// The struct of the diagnostics' levels
    Levels,
    /// Its field for a diagnostic, by the constructor's name, and that in snake_case
    LevelField { name: &'a str, field: &'a str },
    /// One of `Style::diagnostic_parts`
    DiagnosticPart(&'static str),
    /// What the names of a start rule are made of
    Start(&'a str),
    /// A function or type for a start rule: one of `Style::start_parts`
    StartPart { start: &'a str, part: &'static str },
}

/// Where a name must be the only one of its kind
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Module,
    /// The constructors of one type
    Members,
    /// The same, but one may have the name of the type
    Cases,
    /// The values of one feature
    Values,
    /// The constructors of all types
    Ctors,
    Terminals,
    FeatureFields,
    States,
    Externs,
    LevelFields,
    /// The names for a start rule, which all get the `_` if one of them is taken in the module
    Start,
    /// It is as it is, also if it is there twice
    Free,
}

/// What a target calls things
pub trait Style {
    /// The scope and the name if it is free. None: the target does not define it
    fn name(&self, what: What) -> Option<(Scope, String)>;

    /// Names that are taken from the start; `Members` and `Values`: for each type and feature
    fn reserved(&self, scope: Scope) -> Vec<String>;

    /// The names of the runtime in `Scope::Module` that are there only if a skip has a name
    fn skipped(&self) -> &'static [&'static str] {
        &["SkippedText", "SkippedList"]
    }

    /// Whether the target can have the name in this scope, when `reserved` cannot list those that it can't
    fn is_legal(&self, _scope: Scope, _name: &str) -> bool {
        true
    }

    /// The type of syntax errors, which the runtime defines
    fn syntax_error(&self) -> String;

    /// A field of a constructor or record. `own_loc`: it is the location of the node, `loc: loc`;
    /// `auto_loc`: the runtime adds one beside it
    fn field(&self, name: &str, own_loc: bool, auto_loc: bool) -> String;

    /// Argument `k` of a constructor whose arguments have no names
    fn position(&self, k: usize) -> String {
        format!("f{}", k)
    }

    /// The field with the location of a constructor that has no `loc: loc`; `taken`: it has a field `loc`
    fn auto_loc(&self, _taken: bool) -> String {
        "loc".into()
    }

    /// Whether the constructors of a type are named right after it, or after all types
    fn ctors_with_type(&self) -> bool {
        false
    }

    fn type_parts(&self, _kind: Kind) -> &'static [&'static str] {
        &[]
    }

    /// For a record too
    fn ctor_parts(&self, _kind: Kind) -> &'static [&'static str] {
        &[]
    }

    fn diagnostic_parts(&self) -> &'static [&'static str] {
        &[]
    }

    /// In the order in which they are named. A part for the `#[check]` function is called `check`,
    /// and is only there if the rule has one
    fn start_parts(&self) -> &'static [&'static str];

    /// Whether two functions with different parameters can have one name: `parse_x_tokens` for the text
    /// of a rule `x_tokens`, and for the tokens of `x`
    fn overloads(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Names {
    pub terminals: Vec<String>,
    pub types: Vec<TypeNames>,
    /// Empty without features
    pub features: String,
    pub feature: Vec<FeatureNames>,
    /// Empty without handlers
    pub states: String,
    /// By handler
    pub state: Vec<String>,
    pub funs: Vec<String>,
    pub externs: Vec<String>,
    /// Empty without diagnostics, as the next ones
    pub levels: String,
    pub level_fields: Vec<String>,
    pub diagnostic_parts: HashMap<&'static str, String>,
    pub starts: Vec<StartNames>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypeNames {
    pub name: String,
    pub parts: HashMap<&'static str, String>,
    pub ctors: Vec<CtorNames>,
    /// Of a record: its fields, and its parts
    pub record: CtorNames,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CtorNames {
    pub name: String,
    pub parts: HashMap<&'static str, String>,
    pub fields: Vec<String>,
    /// The field with the location, unless one of `fields` is it (`loc: loc`)
    pub auto_loc: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FeatureNames {
    pub field: String,
    /// Empty for a boolean
    pub ty: String,
    pub values: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartNames {
    pub base: String,
    pub parts: HashMap<&'static str, String>,
}

/// The names of the fields of a constructor (`ctor`) or record, which `field` gives (see `Style::field`),
/// without two of the same: the later one gets a `_` at its end, until it is free. `loc: loc` comes first.
pub fn field_names(fs: &[Field], ctor: bool, field: impl Fn(&str, bool, bool) -> String) -> Vec<String> {
    let own = |f: &Field| ctor && f.name == "loc" && f.ty == Ty::Loc;
    let auto = ctor && !fs.iter().any(own);
    let mut seen = HashSet::new();
    let mut out = vec![String::new(); fs.len()];
    for first in [true, false] {
        for (f, out) in fs.iter().zip(&mut out).filter(|(f, _)| own(f) == first) {
            *out = field(&f.name, first, auto);
            while !seen.insert(out.clone()) {
                out.push('_');
            }
        }
    }
    out
}

/// The field with the location, beside those that the constructor has
pub fn auto_loc_name(mut name: String, fields: &[String]) -> String {
    while fields.contains(&name) {
        name.push('_');
    }
    name
}

struct Namer<'a> {
    style: &'a dyn Style,
    taken: HashMap<Scope, HashSet<String>>,
}

impl Namer<'_> {
    /// Empty if the target does not define it
    fn name(&mut self, what: What) -> String {
        let Some((scope, mut name)) = self.style.name(what) else { return String::new() };
        if !matches!(scope, Scope::Free | Scope::Start) {
            let taken = self.taken.entry(scope).or_insert_with(|| self.style.reserved(scope).into_iter().collect());
            while taken.contains(&name) || !self.style.is_legal(scope, &name) {
                name.push('_');
            }
            taken.insert(name.clone());
        }
        name
    }

    fn parts<'p>(&mut self, parts: &[&'static str], what: impl Fn(&'static str) -> What<'p>) -> HashMap<&'static str, String> {
        parts.iter().map(|&p| (p, self.name(what(p)))).collect()
    }

    fn fields(&self, payload: &Payload, out: &mut CtorNames) {
        match payload {
            Payload::None => {}
            Payload::Tuple(ts) => out.fields = (0..ts.len()).map(|k| self.style.position(k)).collect(),
            Payload::Record(fs) => {
                out.fields = field_names(fs, true, |name, own, auto| self.style.field(name, own, auto));
                if fs.iter().any(|f| f.name == "loc" && f.ty == Ty::Loc) {
                    return;
                }
            }
        }
        let taken = matches!(payload, Payload::Record(fs) if fs.iter().any(|f| f.name == "loc"));
        out.auto_loc = Some(auto_loc_name(self.style.auto_loc(taken), &out.fields));
    }

    fn ctors(&mut self, d: &TypeDecl, kind: Kind, t: &mut TypeNames) {
        // The members of this type
        self.taken.remove(&Scope::Members);
        self.taken.remove(&Scope::Cases);
        let TypeKind::Variant(cs) = &d.kind else { return };
        if self.style.name(What::Ctor { ty: &t.name, spec_ty: &d.name, name: "A", kind }).is_some_and(|(s, _)| s == Scope::Members) {
            let mut taken: HashSet<String> = self.style.reserved(Scope::Members).into_iter().collect();
            taken.insert(t.name.clone());
            self.taken.insert(Scope::Members, taken);
        }
        for c in cs {
            let mut n = CtorNames { name: self.name(What::Ctor { ty: &t.name, spec_ty: &d.name, name: &c.name, kind }), ..Default::default() };
            if self.style.ctors_with_type() {
                n.parts = self.parts(self.style.ctor_parts(kind), |part| What::CtorPart { ctor: &n.name, spec_ty: &d.name, name: &c.name, part });
            }
            self.fields(&c.payload, &mut n);
            t.ctors.push(n);
        }
    }
}

/// None for the type of syntax errors
fn kind(c: &Checked, k: usize) -> Option<Kind> {
    let d = &c.types.decls[k];
    match &d.kind {
        _ if k == c.syntax_error_type.0 as usize => None,
        TypeKind::Variant(_) if d.is_enum() => Some(Kind::Enum),
        TypeKind::Variant(_) => Some(Kind::Variant),
        TypeKind::Record(_) => Some(Kind::Record),
        TypeKind::Pending => unreachable!("a checked spec"),
    }
}

/// All public names of a spec's module. The order in which they are claimed is part of the
/// interface of generated code: it decides who gets the `_`.
pub fn names(c: &Checked, g: &Grammar, style: &dyn Style) -> Names {
    let mut n = Namer { style, taken: HashMap::new() };
    let mut out = Names { terminals: crate::backend::terminal_idents(g, c).iter().map(|t| n.name(What::Terminal(t))).collect(), ..Default::default() };
    if !c.kept.is_empty() {
        let taken = n.taken.entry(Scope::Module).or_insert_with(|| style.reserved(Scope::Module).into_iter().collect());
        taken.extend(style.skipped().iter().map(|s| s.to_string()));
    }
    for (k, d) in c.types.decls.iter().enumerate() {
        let mut t = TypeNames::default();
        match kind(c, k) {
            None => t.name = style.syntax_error(),
            Some(kind) => {
                t.name = n.name(What::Type(&d.name));
                t.parts = n.parts(style.type_parts(kind), |part| What::TypePart { ty: &t.name, spec: &d.name, part });
                if style.ctors_with_type() {
                    n.ctors(d, kind, &mut t);
                }
            }
        }
        if let TypeKind::Record(fs) = &d.kind {
            t.record.fields = field_names(fs, false, |name, own, auto| style.field(name, own, auto));
        }
        out.types.push(t);
    }
    if !style.ctors_with_type() {
        for (k, d) in c.types.decls.iter().enumerate() {
            if let Some(kind) = kind(c, k) {
                n.ctors(d, kind, &mut out.types[k]);
            }
        }
        for (k, d) in c.types.decls.iter().enumerate() {
            let Some(kind) = kind(c, k) else { continue };
            let (t, parts) = (&mut out.types[k], style.ctor_parts(kind));
            match &d.kind {
                TypeKind::Variant(cs) => {
                    for (c, x) in cs.iter().zip(&mut t.ctors) {
                        x.parts = n.parts(parts, |part| What::CtorPart { ctor: &x.name, spec_ty: &d.name, name: &c.name, part });
                    }
                }
                _ => t.record.parts = n.parts(parts, |part| What::CtorPart { ctor: &t.name, spec_ty: &d.name, name: &d.name, part }),
            }
        }
    }
    out.externs = c.externs.iter().map(|x| n.name(What::Extern(&x.name))).collect();
    if !c.features.is_empty() {
        out.features = n.name(What::Features);
    }
    for f in &c.features {
        let mut x = FeatureNames { field: n.name(What::FeatureField(&f.name)), ..Default::default() };
        if !f.is_bool() {
            x.ty = n.name(What::Feature(&f.name));
            n.taken.remove(&Scope::Values);
            x.values = f.values.iter().map(|v| n.name(What::FeatureValue { ty: &x.ty, feature: &f.name, value: v })).collect();
        }
        out.feature.push(x);
    }
    if !c.handlers.is_empty() {
        out.states = n.name(What::States);
        out.state = c.handlers.iter().map(|h| n.name(What::State(&h.name))).collect();
    }
    out.funs = c.funs.iter().map(|f| n.name(What::Fun(&f.name))).collect();
    if !c.diagnostics.is_empty() {
        out.levels = n.name(What::Levels);
        out.level_fields = c.diagnostics.iter().map(|d| n.name(What::LevelField { name: &d.name, field: &d.field() })).collect();
        out.diagnostic_parts = n.parts(style.diagnostic_parts(), What::DiagnosticPart);
    }
    // The functions of the rules before, by part and name
    let mut others: Vec<(&'static str, String)> = vec![];
    for &(rule, _) in &g.starts {
        let r = &c.rules[rule];
        let mut base = n.name(What::Start(&r.name));
        // Those that are not claimed one by one
        let parts = |base: &str| -> Vec<(&'static str, String, Scope)> {
            let all = style.start_parts().iter().filter_map(|&part| style.name(What::StartPart { start: base, part }).map(|(s, f)| (part, f, s)));
            all.filter(|(_, _, s)| *s != Scope::Module).collect()
        };
        let clash = |(part, f, s): &(&str, String, Scope)| {
            others.iter().any(|(p, o)| o == f && (p == part || !style.overloads())) || *s == Scope::Start && n.taken.get(&Scope::Module).is_some_and(|t| t.contains(f))
        };
        while parts(&base).iter().any(clash) {
            base.push('_');
        }
        others.extend(parts(&base).into_iter().map(|(p, f, _)| (p, f)));
        let parts: Vec<&'static str> = style.start_parts().iter().copied().filter(|p| !p.eq_ignore_ascii_case("check") || r.check.is_some()).collect();
        let parts = n.parts(&parts, |part| What::StartPart { start: &base, part });
        out.starts.push(StartNames { base, parts });
    }
    out
}

/// The names of the variables of a function, by variable; empty for those that are printed in place.
/// `legal` makes a name of the spec one of the target, and `taken` knows the names that are not free: of
/// those that end in `_` and a number only some, or no name is ever found. (`legal` is the place for a
/// prefix that the target has for itself.)
/// Each name is there once in the function.
pub fn locals(f: &Fun, plan: &Plan, legal: &dyn Fn(&str) -> String, taken: &dyn Fn(&str) -> bool) -> Vec<String> {
    let all: HashSet<&str> = f.vars.iter().map(|v| v.name.as_str()).collect();
    let mut used: HashSet<String> = HashSet::new();
    let mut name = |(k, v): (usize, &crate::ir::code::Var)| {
        if plan.place(VarId(k as u32)) == Place::InPlace {
            return String::new();
        }
        // `x_2` is another `x`, which may not be there any more
        let base = v.name.rsplit_once('_').filter(|(b, n)| all.contains(b) && n.bytes().all(|c| c.is_ascii_digit())).map_or(v.name.as_str(), |(b, _)| b);
        let base = legal(base);
        let mut out = base.clone();
        let mut n = 2;
        while taken(&out) || !used.insert(out.clone()) {
            out = format!("{}_{}", base, n);
            n += 1;
        }
        out
    };
    f.vars.iter().enumerate().map(&mut name).collect()
}
