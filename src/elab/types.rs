//! Internal type representation, type table, and unification.

use crate::span::Span;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeId(pub u32);

/// Two types that do not unify.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mismatch;

#[derive(Clone, Debug, PartialEq)]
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
    Tuple(Vec<Ty>),
    /// Type variable under inference
    Var(u32),
    /// Type after an error. Unifies with anything, suppressing cascading errors.
    Error,
}

impl Ty {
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
            Ty::Tuple(ts) => ts.iter().any(|t| t.has_var()),
            _ => false,
        }
    }
    pub fn is_error(&self) -> bool {
        match self {
            Ty::Error => true,
            Ty::List(t) | Ty::Option(t) => t.is_error(),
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
pub const TYPE_CONSTRUCTORS: &[&str] = &["List", "Option"];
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
            Ty::Tuple(ts) => Ty::Tuple(ts.iter().map(|t| self.zonk(t)).collect()),
            t => t,
        }
    }

    fn occurs(&self, v: u32, ty: &Ty) -> bool {
        match self.resolve(ty) {
            Ty::Var(w) => v == w,
            Ty::List(t) | Ty::Option(t) => self.occurs(v, &t),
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
    StringOfInt,
    StringConcat,
    ListRev,
    ListLength,
    /// `trace(e)`: `e`; `polyacc run` also prints it (a debugging aid)
    Trace,
    /// `loc_of(x)`: the location of the action that built `x`, a value of a variant type
    LocOf,
    /// `at(l, x)`: `x` (a value of a variant type) with the location `l`
    At,
    /// Integer arithmetic on 64-bit two's complement values (wrapping): `int_add(a, b)`, ...
    /// `int_div` and `int_rem` truncate toward zero and give 0 for a zero divisor; shifts by a
    /// count outside 0..=63 give 0 (`int_shr` is arithmetic)
    IntAdd,
    IntSub,
    IntMul,
    IntDiv,
    IntRem,
    IntLt,
    IntLe,
    IntAnd,
    IntOr,
    IntXor,
    IntShl,
    IntShr,
    /// `chars(s)`: the characters of a string, each a string of one character
    Chars,
    /// `char_code(s)`: the code point of the first character of `s` (-1 if empty)
    CharCode,
    /// `char_of(n)`: the one-character string of code point `n` (U+FFFD if not a valid one)
    CharOf,
}

impl Builtin {
    pub const ALL: &'static [Builtin] = &[
        Builtin::IntOfString,
        Builtin::FloatOfString,
        Builtin::StringOfInt,
        Builtin::StringConcat,
        Builtin::ListRev,
        Builtin::ListLength,
        Builtin::Trace,
        Builtin::LocOf,
        Builtin::At,
        Builtin::IntAdd,
        Builtin::IntSub,
        Builtin::IntMul,
        Builtin::IntDiv,
        Builtin::IntRem,
        Builtin::IntLt,
        Builtin::IntLe,
        Builtin::IntAnd,
        Builtin::IntOr,
        Builtin::IntXor,
        Builtin::IntShl,
        Builtin::IntShr,
        Builtin::Chars,
        Builtin::CharCode,
        Builtin::CharOf,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Builtin::IntOfString => "parse_int",
            Builtin::FloatOfString => "parse_float",
            Builtin::StringOfInt => "int_to_string",
            Builtin::StringConcat => "concat",
            Builtin::ListRev => "reverse",
            Builtin::ListLength => "len",
            Builtin::Trace => "trace",
            Builtin::LocOf => "loc_of",
            Builtin::At => "at",
            Builtin::IntAdd => "int_add",
            Builtin::IntSub => "int_sub",
            Builtin::IntMul => "int_mul",
            Builtin::IntDiv => "int_div",
            Builtin::IntRem => "int_rem",
            Builtin::IntLt => "int_lt",
            Builtin::IntLe => "int_le",
            Builtin::IntAnd => "int_and",
            Builtin::IntOr => "int_or",
            Builtin::IntXor => "int_xor",
            Builtin::IntShl => "int_shl",
            Builtin::IntShr => "int_shr",
            Builtin::Chars => "chars",
            Builtin::CharCode => "char_code",
            Builtin::CharOf => "char_of",
        }
    }

    pub fn from_name(s: &str) -> Option<Builtin> {
        Builtin::ALL.iter().copied().find(|b| b.name() == s)
    }

    /// Return the (parameters, return) types with fresh type variables.
    pub fn signature(self, u: &mut Unifier) -> (Vec<Ty>, Ty) {
        match self {
            Builtin::IntOfString => (vec![Ty::String], Ty::Int),
            Builtin::FloatOfString => (vec![Ty::String], Ty::Float),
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
            Builtin::IntLt | Builtin::IntLe => (vec![Ty::Int, Ty::Int], Ty::Bool),
            Builtin::IntAdd
            | Builtin::IntSub
            | Builtin::IntMul
            | Builtin::IntDiv
            | Builtin::IntRem
            | Builtin::IntAnd
            | Builtin::IntOr
            | Builtin::IntXor
            | Builtin::IntShl
            | Builtin::IntShr => (vec![Ty::Int, Ty::Int], Ty::Int),
            Builtin::Chars => (vec![Ty::String], Ty::list(Ty::String)),
            Builtin::CharCode => (vec![Ty::String], Ty::Int),
            Builtin::CharOf => (vec![Ty::Int], Ty::String),
        }
    }
}
