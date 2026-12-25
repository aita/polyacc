//! Types in TypeScript: how they are written, their definitions, and their S-expressions.

use super::{ts_str, Emitter, KEYWORDS};
use crate::emit::names::CtorNames;
use crate::emit::Program;
use crate::ir::code::*;

/// How a declared type is represented
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A union of strings
    Enum,
    /// A union of interfaces, told apart by `tag`
    Variant,
    Record,
    /// An interface that the runtime defines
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

    pub fn kind(&self, def: usize) -> Kind {
        let d = &self.types().defs[def];
        match &d.kind {
            _ if def == self.p.c.syntax_error_type.0 as usize => Kind::SyntaxError,
            TypeDefKind::Variant(_) if d.is_enum => Kind::Enum,
            TypeDefKind::Variant(_) => Kind::Variant,
            TypeDefKind::Record(_) => Kind::Record,
        }
    }

    pub fn name(&self, def: usize) -> &'a str {
        &self.p.names.types[def].name
    }

    /// The string that says which constructor it is
    pub fn tag(&self, def: usize, ctor: usize) -> String {
        ts_str(self.hosts.get(def).map_or_else(|| self.types().ctors(def)[ctor].name.as_str(), |h| &h.ctors[ctor].0))
    }

    /// The property with that string
    pub fn tag_field(&self, def: usize) -> &str {
        self.hosts.get(def).map_or("tag", |h| &h.tag)
    }

    /// The type of this without `readonly`, which the host's types may not have. None: it has none
    pub fn mutable(&self, t: TyId) -> Option<String> {
        let of = |t: TyId| self.mutable(t).unwrap_or_else(|| self.ts(t));
        Some(match self.types().get(t) {
            Type::List(x) => match self.types().get(*x) {
                Type::Option(_) => format!("({})[]", of(*x)),
                _ => format!("{}[]", of(*x)),
            },
            Type::Tuple(ts) => format!("[{}]", ts.iter().map(|t| of(*t)).collect::<Vec<_>>().join(", ")),
            Type::Option(x) if self.wrapped(*x) => return None,
            Type::Option(x) => format!("{} | null", self.mutable(*x)?),
            _ => return None,
        })
    }

    /// The interface of a constructor, and the function that makes its values
    pub fn ctor(&self, def: usize, ctor: usize) -> &'a str {
        &self.p.names.types[def].ctors[ctor].name
    }

    /// The type of the elements of a list, or of what is in an option
    pub fn elem(&self, t: TyId) -> TyId {
        match self.types().get(t) {
            Type::List(x) | Type::Option(x) => *x,
            t => unreachable!("elements of {:?}", t),
        }
    }

    /// Whether these are linked lists (`$List`): those whose values stay in the module. Their rest is
    /// there, and an element is prepended to them in constant time. All others are arrays, as the user
    /// of the parser sees them, and `[x, ..xs]` and the rest of a list copy those.
    pub fn linked(&self, t: TyId) -> bool {
        matches!(self.types().get(t), Type::List(_)) && !self.p.facts[t.index()].public
    }

    /// Whether this function makes the array of a comprehension: it pushes the elements on its last
    /// argument, which has them in the order of the comprehension, and not backwards as in the IR
    pub fn pushes(&self, f: FunId) -> bool {
        self.p.c.funs.get(f.index()).is_some_and(|i| i.collects) && !self.linked(self.p.code.fun(f).ret)
    }

    /// Whether `Some(x)` of an option of this type is `{ some: x }`: when `x` may itself be null
    pub fn wrapped(&self, t: TyId) -> bool {
        matches!(self.types().get(t), Type::Option(_))
    }

    /// Whether TypeScript may know of a variable of this type that it has only some of its values
    pub fn union(&self, t: TyId) -> bool {
        match self.types().get(t) {
            Type::Bool | Type::Option(_) => true,
            Type::Named(d) => matches!(&self.types().defs[*d].kind, TypeDefKind::Variant(cs) if cs.len() > 1),
            _ => false,
        }
    }

    pub fn ts(&self, t: TyId) -> String {
        match self.types().get(t) {
            Type::Int => "bigint".into(),
            Type::Float => "number".into(),
            Type::Bool => "boolean".into(),
            Type::Str => "string".into(),
            Type::Loc => "Loc".into(),
            Type::Unit => "Unit".into(),
            Type::Named(d) => self.name(*d).into(),
            Type::List(x) if self.linked(t) => format!("$List<{}>", self.ts(*x)),
            Type::List(x) => {
                let e = self.ts(*x);
                if e.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') { format!("readonly {}[]", e) } else { format!("ReadonlyArray<{}>", e) }
            }
            Type::Option(x) if self.wrapped(*x) => format!("Some<{}> | null", self.ts(*x)),
            Type::Option(x) => format!("{} | null", self.ts(*x)),
            Type::Tuple(ts) => format!("readonly [{}]", ts.iter().map(|t| self.ts(*t)).collect::<Vec<_>>().join(", ")),
            Type::Map(k, v) => format!("PersistentMap<{}, {}>", self.ts(*k), self.ts(*v)),
        }
    }

    /// The expression for the S-expression of `v`, which has type `t`. `depth` keeps the parameters of
    /// lambdas apart.
    pub fn sexp(&self, t: TyId, v: &str, depth: usize) -> String {
        let lambda = |t: TyId, p: String| format!("({}: {}) => {}", p, self.ts(t), self.sexp(t, &p, depth + 1));
        match self.types().get(t) {
            Type::Int => format!("{}.toString()", v),
            Type::Float => format!("$sexpFloat({})", v),
            Type::Bool => format!("({} ? \"true\" : \"false\")", v),
            Type::Str => format!("$sexpStr({})", v),
            Type::Unit => "\"()\"".into(),
            Type::Loc => format!("$sexpLoc({})", v),
            Type::Named(d) if self.kind(*d) == Kind::SyntaxError => format!("$sexpSyntaxError({})", v),
            Type::Named(d) => format!("$sx_{}({})", d, v),
            Type::List(x) => {
                let v = if self.linked(t) { format!("$toArray({})", v) } else { v.to_string() };
                format!("$sexpList({}, {})", v, lambda(*x, format!("e{}", depth)))
            }
            Type::Option(x) => format!("({} === null ? \"None\" : \"(Some \" + {} + \")\")", v, self.sexp(*x, &self.inner(*x, v), depth + 1)),
            Type::Tuple(ts) => {
                let parts: Vec<String> = ts.iter().enumerate().map(|(i, t)| self.sexp(*t, &format!("{}[{}]", v, i), depth + 1)).collect();
                format!("(\"#(\" + {} + \")\")", parts.join(" + \" \" + "))
            }
            Type::Map(k, x) => {
                let cmp = match self.types().get(*k) {
                    Type::Int => "$cmpInt".to_string(),
                    Type::Bool => "$cmpBool".to_string(),
                    Type::Str => "$cmpStr".to_string(),
                    Type::Named(d) => format!("$cmpEnum_{}", d),
                    t => unreachable!("map key of type {:?}", t),
                };
                format!("$sexpMap({}, {}, {}, {})", v, cmp, lambda(*k, format!("k{}", depth)), lambda(*x, format!("v{}", depth)))
            }
        }
    }

    /// What is in the option `v`, which is not None. `t`: its type
    pub fn inner(&self, t: TyId, v: &str) -> String {
        if self.wrapped(t) { format!("{}!.some", v) } else { format!("{}!", v) }
    }
}

/// The parameters for some fields: reserved words get `_`
fn params(fields: &[&String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for f in fields {
        let mut p = f.to_string();
        while KEYWORDS.contains(&p.as_str()) || out.contains(&p) {
            p.push('_');
        }
        out.push(p);
    }
    out
}

/// The property for a field, of its parameter (`f` or `case: case_`)
fn prop(f: &str, param: &str) -> String {
    if param == f { f.to_string() } else { format!("{}: {}", f, param) }
}

impl Emitter<'_> {
    /// The interface of a constructor or record, and the function that makes its values
    fn node(&mut self, tag: &str, n: &CtorNames, name: &str, fields: &[Field]) {
        let x = self.x;
        self.line(format!("export interface {} {{", name));
        self.line(format!("  readonly tag: {};", ts_str(tag)));
        for (n, f) in n.fields.iter().zip(fields) {
            self.line(format!("  readonly {}: {};", n, x.ts(f.ty)));
        }
        if let Some(l) = &n.auto_loc {
            self.line("  /** Where the value was built (not compared by toSexp) */");
            self.line(format!("  readonly {}: Loc;", l));
        }
        self.line("}");
        self.line("");
        let all: Vec<&String> = n.fields.iter().chain(&n.auto_loc).collect();
        let names = params(&all);
        let types = fields.iter().map(|f| x.ts(f.ty)).chain(n.auto_loc.iter().map(|_| "Loc = NO_LOC".into()));
        let ps: Vec<String> = names.iter().zip(types).map(|(p, t)| format!("{}: {}", p, t)).collect();
        let props: Vec<String> = std::iter::once(format!("tag: {}", ts_str(tag))).chain(all.iter().zip(&names).map(|(f, p)| prop(f, p))).collect();
        self.line(format!("export function {}({}): {} {{", name, ps.join(", "), name));
        self.line(format!("  return {{ {} }};", props.join(", ")));
        self.line("}");
        self.line("");
    }

    pub(super) fn types(&mut self) {
        let x = self.x;
        for (i, d) in x.types().defs.iter().enumerate() {
            let (name, names) = (x.name(i), &x.p.names.types[i]);
            let host = x.hosts.get(i).is_some();
            match (x.kind(i), &d.kind) {
                (Kind::Enum, TypeDefKind::Variant(cs)) => {
                    let vs: Vec<String> = (0..cs.len()).map(|k| x.tag(i, k)).collect();
                    if !host {
                        self.line(format!("/** The enum `{}`. */", d.name));
                        self.line(format!("export type {} = {};", name, vs.join(" | ")));
                    }
                    let ord: Vec<String> = vs.iter().enumerate().map(|(k, v)| format!("{}: {}", v, k)).collect();
                    self.line(format!("const $ORD_{}: {{ readonly [k in {}]: number }} = {{ {} }};", i, name, ord.join(", ")));
                    self.line(format!("function $cmpEnum_{}(a: {}, b: {}): number {{", i, name, name));
                    self.line(format!("  return $ORD_{}[a] - $ORD_{}[b];", i, i));
                    self.line("}");
                    self.line("");
                }
                _ if host => {}
                (Kind::Variant, TypeDefKind::Variant(cs)) => {
                    let alts: Vec<&str> = (0..cs.len()).map(|k| x.ctor(i, k)).collect();
                    self.line(format!("/** The variant type `{}` (discriminated by `tag`). */", d.name));
                    self.line(format!("export type {} = {};", name, alts.join(" | ")));
                    self.line("");
                    for (c, n) in cs.iter().zip(&names.ctors) {
                        self.line(format!("/** The constructor `{}` of `{}`. */", c.name, d.name));
                        self.node(&c.name, n, &n.name, &c.fields);
                    }
                }
                (Kind::Record, TypeDefKind::Record(fs)) => {
                    self.line(format!("/** The record type `{}`. */", d.name));
                    self.node(&d.name, &names.record, name, fs);
                }
                _ => {}
            }
        }
    }

    /// `$loc_<T>` and `$at_<T>` for each variant type: a value's location, and the value with another
    pub(super) fn helpers(&mut self) {
        let x = self.x;
        for (i, d) in x.types().defs.iter().enumerate() {
            let (Kind::Variant, TypeDefKind::Variant(cs)) = (x.kind(i), &d.kind) else { continue };
            let name = x.name(i);
            if let Some(h) = x.hosts.get(i) {
                if let Some(l) = &h.loc {
                    self.line(format!("function $loc_{}(x: {}): Loc {{", i, name));
                    self.line(format!("  return $ofHost(x.{});", l));
                    self.line("}");
                    self.line("");
                }
                self.line(format!("function $at_{}({}: Loc, x: {}): {} {{", i, if h.loc.is_some() { "l" } else { "_l" }, name, name));
                self.line(h.loc.as_ref().map_or("  return x;".into(), |l| format!("  return {{ ...x, {}: $toHost(l) }};", l)));
                self.line("}");
                self.line("");
                continue;
            }
            // The field with the location: the automatic one, or the user's
            let locs: Vec<&str> = cs.iter().zip(&x.p.names.types[i].ctors).map(|(c, n)| n.auto_loc.as_deref().unwrap_or_else(|| &n.fields[c.own_loc.expect("a location")])).collect();
            let of = |what: &dyn Fn(&str) -> String| {
                if locs.iter().all(|f| *f == "loc") {
                    return vec![format!("  return {};", what("loc"))];
                }
                let cases = cs.iter().zip(&locs).flat_map(|(c, f)| [format!("    case {}:", ts_str(&c.name)), format!("      return {};", what(f))]);
                std::iter::once("  switch (x.tag) {".to_string()).chain(cases).chain(["  }".into()]).collect()
            };
            self.line(format!("function $loc_{}(x: {}): Loc {{", i, name));
            of(&|f| format!("x.{}", f)).iter().for_each(|l| self.line(l));
            self.line("}");
            self.line("");
            self.line(format!("function $at_{}(l: Loc, x: {}): {} {{", i, name, name));
            of(&|f| format!("{{ ...x, {}: l }}", f)).iter().for_each(|l| self.line(l));
            self.line("}");
            self.line("");
        }
    }

    pub(super) fn sexp(&mut self) {
        let x = self.x;
        let parts = |tag: &str, names: &CtorNames, fields: &[Field], host: bool| {
            let each = names.fields.iter().zip(fields).map(|(n, f)| {
                let v = format!("v.{}", n);
                let v = if host && *x.types().get(f.ty) == Type::Loc { format!("$ofHost({})", v) } else { v };
                let s = x.sexp(f.ty, &v, 0);
                f.name.as_ref().map_or(s.clone(), |label| format!("{} + {}", ts_str(&format!(":{} ", label)), s))
            });
            std::iter::once(ts_str(tag)).chain(each).collect::<Vec<_>>().join(", ")
        };
        let mut by_tag: Vec<String> = vec![];
        for (i, d) in x.types().defs.iter().enumerate() {
            let names = &x.p.names.types[i];
            let host = x.hosts.get(i).is_some();
            // (`toSexp` cannot tell the host's from others)
            let mut tag = |t: &str| if !host { by_tag.push(format!("  {}: $sx_{} as (v: never) => string,", ts_str(t), i)) };
            if x.kind(i) == Kind::SyntaxError {
                continue;
            }
            self.line(format!("function $sx_{}(v: {}): string {{", i, names.name));
            match &d.kind {
                TypeDefKind::Variant(cs) if d.is_enum && host => {
                    let all: Vec<String> = cs.iter().enumerate().map(|(k, c)| format!("{}: {}", x.tag(i, k), ts_str(&c.name))).collect();
                    self.line(format!("  const names: {{ readonly [k in {}]: string }} = {{ {} }};", names.name, all.join(", ")));
                    self.line("  return names[v];");
                }
                TypeDefKind::Variant(_) if d.is_enum => self.line("  return v;"),
                TypeDefKind::Variant(cs) => {
                    self.line(format!("  switch (v.{}) {{", x.tag_field(i)));
                    for (k, (c, n)) in cs.iter().zip(&names.ctors).enumerate() {
                        self.line(format!("    case {}:", x.tag(i, k)));
                        self.line(format!("      return $sexpNode([{}], \"(\", \")\");", parts(&c.name, n, &c.fields, host)));
                        tag(&c.name);
                    }
                    self.line("  }");
                }
                TypeDefKind::Record(fs) => {
                    self.line(format!("  return $sexpNode([{}], \"{{\", \"}}\");", parts(&d.name, &names.record, fs, host)));
                    tag(&d.name);
                }
            }
            self.line("}");
            self.line("");
        }
        self.line("const $SEXP_BY_TAG: { readonly [tag: string]: (v: never) => string } = {");
        by_tag.iter().for_each(|l| self.line(l));
        self.line("};");
        self.line("");
        self.line(TO_SEXP);
    }
}

const TO_SEXP: &str = r#"/**
 * The canonical S-expression of a value (automatic locations are left out), inferred from the
 * value itself: variants, records, errors, primitives, locations and arrays (as lists). Enum
 * values are strings to it; `toSexp<Start>` knows the type of a start rule's value.
 */
export function toSexp(v: unknown): string {
  if (v === null) return "None";
  if (v === undefined) return "()";
  switch (typeof v) {
    case "bigint":
      return v.toString();
    case "number":
      return $sexpFloat(v);
    case "boolean":
      return v ? "true" : "false";
    case "string":
      return $sexpStr(v);
  }
  if (v instanceof Loc) return $sexpLoc(v);
  if (Array.isArray(v)) return $sexpList(v as unknown[], toSexp);
  if (v instanceof PersistentMap) return $sexpMap(v as PersistentMap<unknown, unknown>, $cmpKey, toSexp, toSexp);
  const tag = (v as { tag?: unknown }).tag;
  if (tag === "SyntaxError") return $sexpSyntaxError(v as SyntaxErrorInfo);
  const f = typeof tag === "string" ? $SEXP_BY_TAG[tag] : undefined;
  if (f !== undefined) return f(v as never);
  if (typeof v === "object" && "some" in v) return "(Some " + toSexp(v.some) + ")";
  throw new Error("toSexp: unsupported value");
}
"#;
