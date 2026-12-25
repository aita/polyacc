//! Types in Go: how they are written, their definitions, and their S-expressions.

use super::{go_str, Emitter};
use crate::emit::Program;
use crate::ir::code::*;
use std::collections::{BTreeSet, HashSet};

/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Enum,
    /// An interface, whose values are pointers to a struct per constructor
    Variant,
    /// A pointer to a struct
    Record,
    /// A record that the runtime defines
    SyntaxError,
}

/// What the parts of the backend read
pub struct Cx<'a> {
    pub p: &'a Program<'a>,
    /// The types that the host has already
    pub hosts: crate::backend::host::Hosts,
}

impl<'a> Cx<'a> {
    pub fn types(&self) -> &'a Types {
        &self.p.code.types
    }

    /// Whether the host can make a value of this enum that is none of its constructors: it can get or
    /// make values of the type
    pub fn is_open(&self, def: usize) -> bool {
        let named = |t: &Type| *t == Type::Named(def);
        self.types().all.iter().zip(&self.p.facts).any(|(t, f)| named(t) && f.public)
    }

    pub fn kind(&self, def: usize) -> Kind {
        let d = &self.types().defs[def];
        match &d.kind {
            _ if def == self.p.c.syntax_error_type.0 as usize => Kind::SyntaxError,
            TypeDefKind::Variant(_) if d.is_enum => Kind::Enum,
            TypeDefKind::Variant(_) => Kind::Variant,
            TypeDefKind::Record(_) => Kind::Record,
        }
    }

    /// The Go name of a declared type, without the `*` of a record
    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    pub fn ctor(&self, def: usize, ctor: usize) -> &'a str {
        &self.p.names.types[def].ctors[ctor].name
    }

    /// The host's type, if it is one or an option of a variant or record of it
    pub fn hosted(&self, t: TyId) -> Option<(usize, &crate::backend::host::Host)> {
        match self.types().all.get(t.index())? {
            Type::Named(d) => Some((*d, self.hosts.get(*d)?)),
            Type::Option(x) if self.nilable(*x) => self.hosted(*x),
            _ => None,
        }
    }

    /// Whether `nil` is no value of the type but can be one in Go: it is the `None` of an option of it.
    /// Other options are pointers, also those of an option, whose `nil` is its own `None`.
    pub fn nilable(&self, t: TyId) -> bool {
        matches!(self.types().get(t), Type::Named(d) if self.kind(*d) != Kind::Enum)
    }

    /// The type of the elements of a list, or of what is in an option
    pub fn elem(&self, t: TyId) -> TyId {
        match self.types().get(t) {
            Type::List(x) | Type::Option(x) => *x,
            t => unreachable!("elements of {:?}", t),
        }
    }

    /// The Go type of a value
    pub fn go(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => "int64".into(),
            Type::Float => "float64".into(),
            Type::Bool => "bool".into(),
            Type::Str => "string".into(),
            Type::Loc => "Loc".into(),
            Type::Unit => "struct{}".into(),
            Type::Named(d) => match self.kind(*d) {
                Kind::Record | Kind::SyntaxError => format!("*{}", self.name(*d)),
                Kind::Enum | Kind::Variant => self.name(*d).into(),
            },
            Type::List(x) => format!("[]{}", self.go(*x)),
            Type::Map(k, v) => format!("*Map[{}, {}]", self.go(*k), self.go(*v)),
            Type::Option(x) if self.nilable(*x) => self.go(*x),
            Type::Option(x) => format!("*{}", self.go(*x)),
            Type::Tuple(ts) => format!("Tuple{}[{}]", ts.len(), ts.iter().map(|t| self.go(*t)).collect::<Vec<_>>().join(", ")),
        }
    }

    /// A Go expression for the S-expression of `v`, which has type `t`, a `tySexp`. `depth` keeps the parameters
    /// of closures apart.
    fn sexp(&self, t: TyId, v: &str, depth: usize) -> String {
        let closure = |t: TyId, p: &str| format!("func({} {}) tySexp {{ return {} }}", p, self.go(t), self.sexp(t, p, depth + 1));
        let e = format!("e{}", depth);
        match self.types().get(t) {
            Type::Int => format!("tySexpText(tyStringOfInt({}))", v),
            Type::Float => format!("tySexpText(tySexpFloat({}))", v),
            Type::Bool => format!("tySexpText(tySexpBool({}))", v),
            Type::Str => format!("tySexpText(tySexpStr({}))", v),
            Type::Unit => "tySexpText(\"()\")".into(),
            Type::Loc => format!("tySexpText(tySexpLoc({}))", v),
            Type::Named(d) if self.kind(*d) == Kind::SyntaxError => format!("tySexpSyntaxError({})", v),
            Type::Named(d) => format!("tySexpT{}({})", d, v),
            Type::List(x) => format!("tySexpList({}, {})", v, closure(*x, &e)),
            Type::Option(x) if self.nilable(*x) => {
                format!("func() tySexp {{ if {} == nil {{ return tySexpText(\"None\") }}; return tySexpOf(\"(Some \", {}, \")\") }}()", v, self.sexp(*x, v, depth + 1))
            }
            Type::Option(x) => format!("tySexpOptPtr({}, {})", v, closure(*x, &e)),
            Type::Map(k, x) => {
                let host = match self.types().get(*k) {
                    Type::Named(d) if self.hosts.get(*d).is_some() => Some(d),
                    _ => None,
                };
                let less = if *self.types().get(*k) == Type::Bool { "tyLessBool".into() } else if let Some(d) = host { format!("func(a, b {}) bool {{ return tyOrderT{}(a) < tyOrderT{}(b) }}", self.go(*k), d, d) } else { format!("func(a, b {}) bool {{ return a < b }}", self.go(*k)) };
                format!("tySexpMap({}, {}, {}, {})", v, less, closure(*k, &format!("k{}", depth)), closure(*x, &e))
            }
            Type::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().enumerate().map(|(i, t)| self.sexp(*t, &format!("{}.F{}", v, i), depth + 1)).collect();
                format!("tySexpNode(\"#(\", \")\", {})", parts.join(", "))
            }
        }
    }
}

impl Emitter<'_> {
    /// A generic struct for each length of a tuple
    pub(super) fn tuple_types(&mut self) {
        let x = self.x;
        let used = x.types().all.iter().zip(&x.p.facts).filter(|(_, f)| f.used);
        let lengths: BTreeSet<usize> = used.filter_map(|(t, _)| if let Type::Tuple(ts) = t { Some(ts.len()) } else { None }).collect();
        for n in lengths {
            let params: Vec<String> = (0..n).map(|i| format!("A{}", i)).collect();
            self.line(format!("// Tuple{} is an immutable {}-tuple.", n, n));
            self.line(format!("type Tuple{}[{} any] struct {{", n, params.join(", ")));
            for (i, p) in params.iter().enumerate() {
                self.line(format!("\tF{} {}", i, p));
            }
            self.line("}");
            self.line("");
        }
    }

    pub(super) fn types(&mut self) {
        let x = self.x;
        for (i, d) in x.types().defs.iter().enumerate() {
            let (name, names) = (x.name(i), &x.p.names.types[i]);
            match (x.kind(i), &d.kind) {
                _ if x.hosts.get(i).is_some() => {}
                (Kind::Enum, TypeDefKind::Variant(cs)) => {
                    self.line(format!("// {} is the enum `{}`.", name, d.name));
                    self.line(format!("type {} int", name));
                    self.line("");
                    self.line("const (");
                    for (k, n) in names.ctors.iter().enumerate() {
                        self.line(if k == 0 { format!("\t{} {} = iota", n.name, name) } else { format!("\t{}", n.name) });
                    }
                    self.line(")");
                    self.line("");
                    self.line(format!("func (v {}) String() string {{", name));
                    self.line("\tswitch v {");
                    for (n, ct) in names.ctors.iter().zip(cs) {
                        self.line(format!("\tcase {}:", n.name));
                        self.line(format!("\t\treturn {}", go_str(&ct.name)));
                    }
                    self.line("\t}");
                    self.line(format!("\treturn \"{}(\" + strconv.Itoa(int(v)) + \")\"", name));
                    self.line("}");
                    self.line("");
                }
                (Kind::Variant, TypeDefKind::Variant(cs)) => {
                    let all: Vec<String> = names.ctors.iter().map(|n| format!("*{}", n.name)).collect();
                    self.line(format!("// {} is the variant type `{}`: one of {}.", name, d.name, all.join(", ")));
                    self.line(format!("type {} interface {{", name));
                    self.line("\ttyTag() int");
                    // A method of its own, so that variant types differ in a type switch (ToSexp)
                    self.line(format!("\ttyIs{}()", name));
                    self.line("\t// Location is the source range the node was built from.");
                    self.line("\tLocation() Loc");
                    self.line(format!("\ttyAt(Loc) {}", name));
                    self.line("}");
                    self.line("");
                    for (k, (ct, n)) in cs.iter().zip(&names.ctors).enumerate() {
                        let cn = &n.name;
                        self.line(format!("// {} is the constructor `{}` of `{}`.", cn, ct.name, d.name));
                        self.line(format!("type {} struct {{", cn));
                        for (f, field) in n.fields.iter().zip(&ct.fields) {
                            self.line(format!("\t{} {}", f, x.go(field.ty)));
                        }
                        if let Some(l) = &n.auto_loc {
                            self.line(format!("\t{} Loc // automatic location (not compared by ToSexp)", l));
                        }
                        self.line("}");
                        self.line("");
                        self.line(format!("func (*{}) tyTag() int {{ return {} }}", cn, k));
                        self.line(format!("func (*{}) tyIs{}() {{}}", cn, name));
                        let loc = match (&n.auto_loc, ct.own_loc) {
                            (Some(l), _) => {
                                // A node built by an extern may leave its automatic location zero
                                self.line(format!("func (n *{}) Location() Loc {{ return tyLocOr(n.{}) }}", cn, l));
                                l
                            }
                            (None, own) => {
                                let l = &n.fields[own.expect("a location")];
                                self.line(format!("func (n *{}) Location() Loc {{ return n.{} }}", cn, l));
                                l
                            }
                        };
                        self.line(format!("func (n *{}) tyAt(l Loc) {} {{ m := *n; m.{} = l; return &m }}", cn, name, loc));
                        self.line("");
                    }
                }
                (Kind::Record, TypeDefKind::Record(fs)) => {
                    self.line(format!("// {} is the record type `{}` (used as *{}).", name, d.name, name));
                    self.line(format!("type {} struct {{", name));
                    for (f, field) in names.record.fields.iter().zip(fs) {
                        self.line(format!("\t{} {}", f, x.go(field.ty)));
                    }
                    self.line("}");
                    self.line("");
                }
                _ => {}
            }
        }
    }

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        let ty = |t: Type| TyId(x.types().all.iter().position(|a| *a == t).map_or(u32::MAX, |k| k as u32));
        let labeled = |f: &Field, s: String| match &f.name {
            Some(n) => format!("tySexpOf({}, {}, \"\")", go_str(&format!(":{} ", n)), s),
            None => s,
        };
        for (i, d) in x.types().defs.iter().enumerate() {
            let names = &x.p.names.types[i];
            let host = x.hosts.get(i).is_some();
            // The arguments of tySexpNode
            let parts = |open: &str, name: &str, close: &str, fields: &[String], fs: &[Field]| {
                let each = fields.iter().zip(fs).map(|(n, f)| {
                    let v = if host && *x.types().get(f.ty) == Type::Loc { format!("tyOfHost(n.{})", n) } else { format!("n.{}", n) };
                    labeled(f, x.sexp(f.ty, &v, 0))
                });
                [go_str(&format!("{}{}", open, name)), go_str(close)].into_iter().chain(each).collect::<Vec<_>>().join(", ")
            };
            match (x.kind(i), &d.kind) {
                (Kind::Enum, TypeDefKind::Variant(cs)) if host => {
                    let all: Vec<String> = cs.iter().map(|c| go_str(&c.name)).collect();
                    self.line(format!("func tySexpT{}(v {}) tySexp {{", i, names.name));
                    self.line(format!("\treturn tySexpText([]string{{{}, {}}}[tyOrderT{}(v)])", all.join(", "), go_str(&format!("{}(?)", d.name)), i));
                    self.line("}");
                }
                (Kind::Enum, _) => self.line(format!("func tySexpT{}(v {}) tySexp {{ return tySexpText(v.String()) }}", i, names.name)),
                (Kind::Variant, TypeDefKind::Variant(cs)) => {
                    self.line(format!("func tySexpT{}(v {}) tySexp {{", i, names.name));
                    self.line("\tswitch n := v.(type) {");
                    for (ct, n) in cs.iter().zip(&names.ctors) {
                        self.line(format!("\tcase *{}:", n.name));
                        self.line("\t\t_ = n");
                        self.line(match ct.fields.is_empty() {
                            true => format!("\t\treturn tySexpText({})", go_str(&ct.name)),
                            false => format!("\t\treturn tySexpNode({})", parts("(", &ct.name, ")", &n.fields, &ct.fields)),
                        });
                    }
                    self.line("\t}");
                    self.line("\tpanic(\"unreachable\")");
                    self.line("}");
                }
                (Kind::Record, TypeDefKind::Record(fs)) => {
                    self.line(format!("func tySexpT{}(n *{}) tySexp {{", i, names.name));
                    self.line(format!("\treturn tySexpNode({})", parts("{", &d.name, "}", &names.record.fields, fs)));
                    self.line("}");
                }
                _ => continue,
            }
            self.line("");
        }
        // ToSexp decides by the Go type, which may be that of several types of the spec
        self.line("// ToSexp converts a value to a canonical S-expression (automatic location fields are omitted).");
        self.line("// A top-level option is shown as its value; nil is None.");
        self.line("func ToSexp(v any) string {");
        self.line("\tswitch x := v.(type) {");
        self.line("\tcase nil:");
        self.line("\t\treturn \"None\"");
        let defs = (0..x.types().defs.len()).map(|d| ty(Type::Named(d)));
        let starts = x.p.c.starts.iter().map(|&s| x.p.rules[s]).chain(x.p.code.handlers.iter().map(|h| h.state));
        let mut seen: HashSet<String> = HashSet::new();
        for t in defs.chain(starts) {
            let of = match x.types().get(t) {
                Type::Option(o) => Some(*o),
                _ => None,
            };
            if let Some((d, h)) = x.hosted(t).filter(|(_, h)| !h.ctors.is_empty() && !h.is_enum) {
                // (Others may implement the interface too)
                let all: Vec<String> = (0..h.ctors.len()).map(|k| format!("*{}", x.ctor(d, k))).filter(|c| seen.insert(c.clone())).collect();
                if !all.is_empty() {
                    self.line(format!("\tcase {}:", all.join(", ")));
                    self.line(format!("\t\treturn tySexpT{}(v.({})).String()", d, x.name(d)));
                }
            } else if seen.insert(x.go(t)) {
                self.line(format!("\tcase {}:", x.go(t)));
                self.line(match of {
                    Some(o) if !x.nilable(o) => format!("\t\tif x == nil {{ return \"None\" }}; return {}.String()", x.sexp(o, "(*x)", 0)),
                    of => format!("\t\treturn {}.String()", x.sexp(of.unwrap_or(t), "x", 0)),
                });
            }
        }
        let scalars = [
            ("int64", "tyStringOfInt(x)"),
            ("float64", "tySexpFloat(x)"),
            ("bool", "tySexpBool(x)"),
            ("string", "tySexpStr(x)"),
            ("Loc", "tySexpLoc(x)"),
            ("struct{}", "\"()\""),
        ];
        for (t, s) in scalars.into_iter().filter(|(t, _)| !seen.contains(*t)) {
            self.line(format!("\tcase {}:", t));
            self.line(format!("\t\treturn {}", s));
        }
        self.line("\t}");
        self.line("\tpanic(\"ToSexp: unsupported value\")");
        self.line("}");
        self.line("");
    }
}
