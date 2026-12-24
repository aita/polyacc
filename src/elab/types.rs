//! Internal type representation, type table, and unification.

use crate::span::Span;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(pub u32);

/// Two types that do not unify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    Float,
    Bool,
    String,
    Loc,
    Unit,
    Named(TypeId),
    List(Box<Ty>),
    Option(Box<Ty>),
    /// `Map<K, V>`: a persistent map; keys are int, string, bool or enum values
    Map(Box<Ty>, Box<Ty>),
    Tuple(Vec<Ty>),
    /// Type variable under inference
    Var(u32),
    /// Type after an error. Unifies with anything, suppressing cascading errors.
    Error,
}

impl Ty {
    /// The types that make up the type: of the elements of a list, the fields of a record, ...
    pub fn parts(&self, types: &TypeTable) -> Vec<Ty> {
        match self {
            Ty::List(x) | Ty::Option(x) => vec![(**x).clone()],
            Ty::Map(k, v) => vec![(**k).clone(), (**v).clone()],
            Ty::Tuple(ts) => ts.clone(),
            Ty::Named(id) => match &types.get(*id).kind {
                TypeKind::Variant(cs) => cs.iter().flat_map(|c| c.payload.tys()).collect(),
                TypeKind::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
                TypeKind::Pending => vec![],
            },
            _ => vec![],
        }
    }

    pub fn list(t: Ty) -> Ty {
        Ty::List(Box::new(t))
    }
    pub fn option(t: Ty) -> Ty {
        Ty::Option(Box::new(t))
    }
    pub fn has_var(&self) -> bool {
        match self {
            Ty::Var(_) => true,
            Ty::List(t) | Ty::Option(t) => t.has_var(),
            Ty::Map(k, v) => k.has_var() || v.has_var(),
            Ty::Tuple(ts) => ts.iter().any(|t| t.has_var()),
            _ => false,
        }
    }
    pub fn is_error(&self) -> bool {
        match self {
            Ty::Error => true,
            Ty::List(t) | Ty::Option(t) => t.is_error(),
            Ty::Map(k, v) => k.is_error() || v.is_error(),
            Ty::Tuple(ts) => ts.iter().any(|t| t.is_error()),
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub ty: Ty,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum Payload {
    None,
    Tuple(Vec<Ty>),
    Record(Vec<Field>),
}

impl Payload {
    pub fn tys(&self) -> Vec<Ty> {
        match self {
            Payload::None => vec![],
            Payload::Tuple(ts) => ts.clone(),
            Payload::Record(fs) => fs.iter().map(|f| f.ty.clone()).collect(),
        }
    }
    pub fn arity(&self) -> usize {
        match self {
            Payload::None => 0,
            Payload::Tuple(ts) => ts.len(),
            Payload::Record(fs) => fs.len(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Ctor {
    pub name: String,
    pub span: Span,
    pub payload: Payload,
}

#[derive(Clone, Debug)]
pub enum TypeKind {
    Variant(Vec<Ctor>),
    Record(Vec<Field>),
    /// Placeholder before the body is resolved, or when resolution failed
    Pending,
}

#[derive(Clone, Debug)]
pub struct TypeDecl {
    pub name: String,
    pub span: Span,
    pub kind: TypeKind,
    /// Constructor name of a record type (`type T = { ... }`: the type name); empty otherwise
    pub ctor: String,
    /// Whether it is a builtin (`SyntaxError`)
    pub builtin: bool,
}

impl TypeDecl {
    /// Type consisting only of nullary constructors (becomes an enum in backends). The built-in
    /// `Diagnostic` never is one: its values carry their location.
    pub fn is_enum(&self) -> bool {
        !self.builtin && matches!(&self.kind, TypeKind::Variant(cs) if cs.iter().all(|c| matches!(c.payload, Payload::None)))
    }
}

#[derive(Default, Debug)]
pub struct TypeTable {
    pub decls: Vec<TypeDecl>,
    pub by_name: HashMap<String, TypeId>,
    /// Constructor name -> (type, index)
    pub ctors: HashMap<String, (TypeId, usize)>,
    /// Constructor name of a record type -> type
    pub record_ctors: HashMap<String, TypeId>,
}

pub const PRIMITIVE_TYPES: &[&str] = &["int", "float", "bool", "string", "loc"];
pub const TYPE_CONSTRUCTORS: &[&str] = &["List", "Option", "Map"];

/// Whether values of the type can be keys of a `Map`: int, string, bool and enum types (and the
/// types not known yet)
pub fn is_map_key(types: &TypeTable, t: &Ty) -> bool {
    match t {
        Ty::Int | Ty::String | Ty::Bool | Ty::Error | Ty::Var(_) => true,
        Ty::Named(id) => types.get(*id).is_enum() || matches!(types.get(*id).kind, TypeKind::Pending),
        _ => false,
    }
}
pub const SYNTAX_ERROR_TYPE: &str = "SyntaxError";
/// The built-in variant type whose constructors are the `diagnostic` declarations (only in specs
/// that have some)
pub const DIAGNOSTIC_TYPE: &str = "Diagnostic";
/// Constructors of the built-in type `Option`
pub const BUILTIN_CTORS: &[&str] = &["Some", "None"];

impl TypeTable {
    pub fn get(&self, id: TypeId) -> &TypeDecl {
        &self.decls[id.0 as usize]
    }

    pub fn add(&mut self, decl: TypeDecl) -> TypeId {
        let id = TypeId(self.decls.len() as u32);
        self.by_name.insert(decl.name.clone(), id);
        self.decls.push(decl);
        id
    }

    pub fn ctor(&self, ty: TypeId, idx: usize) -> &Ctor {
        match &self.get(ty).kind {
            TypeKind::Variant(cs) => &cs[idx],
            _ => panic!("not a variant"),
        }
    }

    pub fn record_fields(&self, ty: TypeId) -> Option<&[Field]> {
        match &self.get(ty).kind {
            TypeKind::Record(fs) => Some(fs),
            _ => None,
        }
    }

    /// The record type whose label set matches exactly (only if there is exactly one such type).
    pub fn record_by_labels(&self, labels: &[&str]) -> Vec<TypeId> {
        let mut want: Vec<&str> = labels.to_vec();
        want.sort();
        (0..self.decls.len() as u32)
            .map(TypeId)
            .filter(|&id| {
                self.record_fields(id).is_some_and(|fs| {
                    let mut have: Vec<&str> = fs.iter().map(|f| f.name.as_str()).collect();
                    have.sort();
                    have == want
                })
            })
            .collect()
    }

    /// Record types that have the given field.
    pub fn records_with_field(&self, label: &str) -> Vec<TypeId> {
        (0..self.decls.len() as u32)
            .map(TypeId)
            .filter(|&id| self.record_fields(id).is_some_and(|fs| fs.iter().any(|f| f.name == label)))
            .collect()
    }

    pub fn show(&self, ty: &Ty) -> String {
        match ty {
            Ty::Int => "int".into(),
            Ty::Float => "float".into(),
            Ty::Bool => "bool".into(),
            Ty::String => "string".into(),
            Ty::Loc => "loc".into(),
            Ty::Unit => "()".into(),
            Ty::Named(id) => self.get(*id).name.clone(),
            Ty::List(t) => format!("List<{}>", self.show(t)),
            Ty::Option(t) => format!("Option<{}>", self.show(t)),
            Ty::Map(k, v) => format!("Map<{}, {}>", self.show(k), self.show(v)),
            Ty::Tuple(ts) => format!("({})", ts.iter().map(|t| self.show(t)).collect::<Vec<_>>().join(", ")),
            Ty::Var(_) => "_".into(),
            Ty::Error => "?".into(),
        }
    }
}

/// Type variable substitution.
#[derive(Default)]
pub struct Unifier {
    subst: Vec<Option<Ty>>,
}

impl Unifier {
    pub fn fresh(&mut self) -> Ty {
        self.subst.push(None);
        Ty::Var((self.subst.len() - 1) as u32)
    }

    /// Resolve only the outermost type variable.
    pub fn resolve(&self, ty: &Ty) -> Ty {
        let mut t = ty.clone();
        while let Ty::Var(v) = t {
            match &self.subst[v as usize] {
                Some(u) => t = u.clone(),
                None => break,
            }
        }
        t
    }

    /// Resolve type variables throughout the type.
    pub fn zonk(&self, ty: &Ty) -> Ty {
        match self.resolve(ty) {
            Ty::List(t) => Ty::list(self.zonk(&t)),
            Ty::Option(t) => Ty::option(self.zonk(&t)),
            Ty::Map(k, v) => Ty::Map(Box::new(self.zonk(&k)), Box::new(self.zonk(&v))),
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| self.zonk(t)).collect()),
            t => t,
        }
    }

    fn occurs(&self, v: u32, ty: &Ty) -> bool {
        match self.resolve(ty) {
            Ty::Var(w) => v == w,
            Ty::List(t) | Ty::Option(t) => self.occurs(v, &t),
            Ty::Map(k, w) => self.occurs(v, &k) || self.occurs(v, &w),
            Ty::Tuple(ts) => ts.iter().any(|t| self.occurs(v, t)),
            _ => false,
        }
    }

    pub fn unify(&mut self, a: &Ty, b: &Ty) -> Result<(), Mismatch> {
        let a = self.resolve(a);
        let b = self.resolve(b);
        match (&a, &b) {
            (Ty::Error, _) | (_, Ty::Error) => Ok(()),
            (Ty::Var(x), Ty::Var(y)) if x == y => Ok(()),
            (Ty::Var(x), t) | (t, Ty::Var(x)) => {
                if self.occurs(*x, t) {
                    return Err(Mismatch);
                }
                self.subst[*x as usize] = Some(t.clone());
                Ok(())
            }
            (Ty::List(x), Ty::List(y)) | (Ty::Option(x), Ty::Option(y)) => self.unify(x, y),
            (Ty::Map(k1, v1), Ty::Map(k2, v2)) => {
                self.unify(k1, k2)?;
                self.unify(v1, v2)
            }
            (Ty::Tuple(xs), Ty::Tuple(ys)) => {
                if xs.len() != ys.len() {
                    return Err(Mismatch);
                }
                for (x, y) in xs.iter().zip(ys) {
                    self.unify(x, y)?;
                }
                Ok(())
            }
            (Ty::Named(x), Ty::Named(y)) if x == y => Ok(()),
            (Ty::Int, Ty::Int)
            | (Ty::Float, Ty::Float)
            | (Ty::Bool, Ty::Bool)
            | (Ty::String, Ty::String)
            | (Ty::Loc, Ty::Loc)
            | (Ty::Unit, Ty::Unit) => Ok(()),
            _ => Err(Mismatch),
        }
    }
}

/// Builtin functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Builtin {
    IntOfString,
    FloatOfString,
    /// `parse_int(s, base: n)`
    IntOfBase,
    /// `parse_float(s, base: 16)`
    FloatOfHex,
    IntToFloat,
    StringOfInt,
    StringOfFloat,
    StringConcat,
    ListRev,
    /// `len(x)` of a list or a string
    ListLength,
    /// `contains(xs, x)` of a list or a string
    Contains,
    First,
    Last,
    StartsWith,
    EndsWith,
    /// `slice(s, from, to)`: characters; negative positions count from the end
    Slice,
    /// `replace(s, from, to)`: every `from`
    Replace,
    /// `remove(s, x)`: `replace(s, x, "")`, which `check_overloaded` makes of it
    Remove,
    Trim,
    TrimStart,
    TrimEnd,
    /// Of ASCII letters, as `ToUpper`
    ToLower,
    ToUpper,
    Split,
    Join,
    /// `unescape(s)`: the escapes `\n`, `\x41`, `\u3042`, `\u{1F600}`, ... replaced
    Unescape,
    /// `trace(e)`: `e`; `polypact run` also prints it (a debugging aid)
    Trace,
    /// `loc_of(x)`: the location of the action that built `x`, a value of a variant type
    LocOf,
    /// `at(l, x)`: `x` (a value of a variant type) with the location `l`
    At,
    /// `same_start(l, m)`: whether two locations begin at the same position
    SameStart,
    /// `chars(s)`: the characters of a string, each a string of one character
    Chars,
    /// `char_code(s)`: the code point of the first character of `s` (-1 if empty)
    CharCode,
    /// `char_of(n)`: the one-character string of code point `n` (U+FFFD if not a valid one)
    CharOf,
    /// A string as a part of the source of a message (see `locale`). A spec cannot write it
    Quote,
    /// `map_empty()`: the empty `Map<K, V>`
    MapEmpty,
    /// `map_get(m, k)`: `Some` of the value of `k`, or `None`
    MapGet,
    /// `map_set(m, k, v)`: `m` with `k` bound to `v` (`m` itself is unchanged: maps are persistent)
    MapSet,
    /// `map_remove(m, k)`: `m` without `k`
    MapRemove,
}

impl Builtin {
    /// Those that a spec can name (the names of the others are taken by one of these)
    pub const ALL: &'static [Builtin] = &[
        Builtin::IntOfString,
        Builtin::FloatOfString,
        Builtin::IntToFloat,
        Builtin::StringOfInt,
        Builtin::StringOfFloat,
        Builtin::StringConcat,
        Builtin::ListRev,
        Builtin::ListLength,
        Builtin::Contains,
        Builtin::First,
        Builtin::Last,
        Builtin::StartsWith,
        Builtin::EndsWith,
        Builtin::Slice,
        Builtin::Replace,
        Builtin::Remove,
        Builtin::Trim,
        Builtin::TrimStart,
        Builtin::TrimEnd,
        Builtin::ToLower,
        Builtin::ToUpper,
        Builtin::Split,
        Builtin::Join,
        Builtin::Unescape,
        Builtin::Trace,
        Builtin::LocOf,
        Builtin::At,
        Builtin::SameStart,
        Builtin::Chars,
        Builtin::CharCode,
        Builtin::CharOf,
        Builtin::MapEmpty,
        Builtin::MapGet,
        Builtin::MapSet,
        Builtin::MapRemove,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Builtin::IntOfString | Builtin::IntOfBase => "parse_int",
            Builtin::FloatOfString | Builtin::FloatOfHex => "parse_float",
            Builtin::IntToFloat => "int_to_float",
            Builtin::StringOfFloat => "float_to_string",
            Builtin::Contains => "contains",
            Builtin::First => "first",
            Builtin::Last => "last",
            Builtin::StartsWith => "starts_with",
            Builtin::EndsWith => "ends_with",
            Builtin::Slice => "slice",
            Builtin::Replace => "replace",
            Builtin::Remove => "remove",
            Builtin::Trim => "trim",
            Builtin::TrimStart => "trim_start",
            Builtin::TrimEnd => "trim_end",
            Builtin::ToLower => "to_lower",
            Builtin::ToUpper => "to_upper",
            Builtin::Split => "split",
            Builtin::Join => "join",
            Builtin::Unescape => "unescape",
            Builtin::StringOfInt => "int_to_string",
            Builtin::StringConcat => "concat",
            Builtin::ListRev => "reverse",
            Builtin::ListLength => "len",
            Builtin::Trace => "trace",
            Builtin::LocOf => "loc_of",
            Builtin::At => "at",
            Builtin::SameStart => "same_start",
            Builtin::Chars => "chars",
            Builtin::CharCode => "char_code",
            Builtin::CharOf => "char_of",
            Builtin::Quote => "quote",
            Builtin::MapEmpty => "map_empty",
            Builtin::MapGet => "map_get",
            Builtin::MapSet => "map_set",
            Builtin::MapRemove => "map_remove",
        }
    }

    pub fn from_name(s: &str) -> Option<Builtin> {
        Builtin::ALL.iter().copied().find(|b| b.name() == s)
    }

    /// Return the (parameters, return) types with fresh type variables.
    pub fn signature(self, u: &mut Unifier) -> (Vec<Ty>, Ty) {
        match self {
            Builtin::IntOfString => (vec![Ty::String], Ty::Int),
            Builtin::IntOfBase => (vec![Ty::String, Ty::Int], Ty::Int),
            Builtin::FloatOfString | Builtin::FloatOfHex => (vec![Ty::String], Ty::Float),
            Builtin::IntToFloat => (vec![Ty::Int], Ty::Float),
            Builtin::StringOfFloat => (vec![Ty::Float], Ty::String),
            Builtin::StartsWith | Builtin::EndsWith => (vec![Ty::String, Ty::String], Ty::Bool),
            Builtin::Slice => (vec![Ty::String, Ty::Int, Ty::Int], Ty::String),
            Builtin::Remove => (vec![Ty::String, Ty::String], Ty::String),
            Builtin::Replace => (vec![Ty::String, Ty::String, Ty::String], Ty::String),
            Builtin::Trim | Builtin::TrimStart | Builtin::TrimEnd | Builtin::ToLower | Builtin::ToUpper | Builtin::Unescape => (vec![Ty::String], Ty::String),
            Builtin::Split => (vec![Ty::String, Ty::String], Ty::list(Ty::String)),
            Builtin::Join => (vec![Ty::list(Ty::String), Ty::String], Ty::String),
            Builtin::First | Builtin::Last => {
                let a = u.fresh();
                (vec![Ty::list(a.clone())], Ty::option(a))
            }
            // (Of lists; `check_overloaded` checks those on strings)
            Builtin::Contains => {
                let a = u.fresh();
                (vec![Ty::list(a.clone()), a], Ty::Bool)
            }
            Builtin::StringOfInt => (vec![Ty::Int], Ty::String),
            Builtin::StringConcat => (vec![Ty::list(Ty::String)], Ty::String),
            Builtin::ListRev => {
                let a = u.fresh();
                (vec![Ty::list(a.clone())], Ty::list(a))
            }
            Builtin::ListLength => {
                let a = u.fresh();
                (vec![Ty::list(a)], Ty::Int)
            }
            Builtin::Trace => {
                let a = u.fresh();
                (vec![a.clone()], a)
            }
            Builtin::LocOf => (vec![u.fresh()], Ty::Loc),
            Builtin::At => {
                let a = u.fresh();
                (vec![Ty::Loc, a.clone()], a)
            }
            Builtin::SameStart => (vec![Ty::Loc, Ty::Loc], Ty::Bool),
            Builtin::Chars => (vec![Ty::String], Ty::list(Ty::String)),
            Builtin::CharCode => (vec![Ty::String], Ty::Int),
            Builtin::CharOf => (vec![Ty::Int], Ty::String),
            Builtin::Quote => (vec![Ty::String], Ty::String),
            Builtin::MapEmpty | Builtin::MapGet | Builtin::MapSet | Builtin::MapRemove => {
                let k = u.fresh();
                let v = u.fresh();
                let m = Ty::Map(Box::new(k.clone()), Box::new(v.clone()));
                match self {
                    Builtin::MapEmpty => (vec![], m),
                    Builtin::MapGet => (vec![m, k], Ty::option(v)),
                    Builtin::MapSet => (vec![m.clone(), k, v], m),
                    _ => (vec![m.clone(), k], m),
                }
            }
        }
    }
}
