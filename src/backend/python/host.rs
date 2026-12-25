//! The types that a module of the user's has already (`--types`, `crate::backend::host`).
//!
//! Its values are made by calling the class with the names of the fields. A location is changed to the host's there, and
//! back where one is read.

use super::{enum_member, py_str, style::PythonStyle, KEYWORDS};
use crate::backend::host::Hosts;
use crate::elab::Checked;
use crate::emit::names::Names;
use crate::grammar::Grammar;
use std::fmt::Write;

pub fn hosts(c: &Checked) -> Hosts {
    c.output.types.as_ref().map(|t| Hosts::new(t, c, &PythonStyle { some: false, plain: false })).unwrap_or_default()
}

/// The module in the generated code
pub fn alias(module: usize) -> String {
    if module == 0 { "_ast".into() } else { format!("_ast{}", module + 1) }
}

pub fn apply(hosts: &Hosts, names: &mut Names) {
    let ty = |m: usize, n: &str| format!("{}.{}", alias(m), n);
    // A member of an enum is written after the type
    hosts.apply(names, ty, |h, n| if h.is_enum { n.into() } else { ty(h.module, n) });
}

pub fn imports(hosts: &Hosts) -> String {
    let mut out = String::new();
    if hosts.loc.is_some() {
        out += "import copy as _copy\n";
    }
    if !hosts.modules.is_empty() {
        out += "import inspect as _inspect\n";
    }
    for (k, m) in hosts.modules.iter().enumerate() {
        let dots = m.len() - m.trim_start_matches('.').len();
        let _ = match m[dots..].rsplit_once('.') {
            _ if dots == 0 => writeln!(out, "import {} as {}", m, alias(k)),
            Some((package, name)) => writeln!(out, "from {}{} import {} as {}", &m[..dots], package, name, alias(k)),
            None => writeln!(out, "from {} import {} as {}", &m[..dots], &m[dots..], alias(k)),
        };
    }
    out
}

/// What S-expressions need: the names in the spec of the members of the host's enums, and its locations
pub fn runtime(hosts: &Hosts, runtime: String) -> String {
    if hosts.modules.is_empty() {
        return runtime;
    }
    let (member, named) = ("                out.append(v.name)\n", "        elif d == \"N\":\n");
    assert!(runtime.contains(member) && runtime.contains(named), "the runtime prints enums and named types");
    let mut out = runtime.replace(member, "                out.append(_HOST_NAMES.get(v, v.name))\n");
    if hosts.loc.is_some() {
        out = out.replace(named, &format!("        elif d == \"h\":\n            todo.append((_of_host(_t.cast(_t.Any, v)), \"l\"))\n{}", named));
    }
    out
}

/// Checked when the parser is imported: without a type checker, a class that does not take the fields of the table would be
/// found only when the parser first makes a value of it
const CHECK: &str = r#"def _check_host(*names: tuple[_t.Any, str, tuple[str, ...] | None]) -> None:
    """The modules have what the table says: members of enumerations, and classes that are called with these names."""
    wrong = []
    for module, name, fields in names:
        x = module
        try:
            for part in name.split("."):
                x = getattr(x, part)
            if fields is not None:
                _inspect.signature(x).bind(**dict.fromkeys(fields))
        except AttributeError:
            wrong.append(f"{module.__name__} has no {name}")
        except TypeError as e:
            wrong.append(f"{module.__name__}.{name}({', '.join(fields or ())}): {e}")
        except ValueError:
            pass  # A class in C can have no signature
    if wrong:
        raise TypeError("the types are not those of the table (polypact build --types):\n  " + "\n  ".join(wrong))


"#;

/// The calls of `CHECK` for the classes and members that the parser uses
fn checks(hosts: &Hosts, c: &Checked) -> String {
    let mut out = format!("{}_check_host(\n", CHECK);
    let mut add = |m: usize, name: &str, fields: Option<Vec<&String>>| {
        let fields = fields.map_or("None".into(), |fs| format!("({})", fs.iter().map(|f| py_str(f) + ",").collect::<Vec<_>>().join(" ")));
        let _ = writeln!(out, "    ({}, {}, {}),", alias(m), py_str(name), fields);
    };
    if let Some(l) = &hosts.loc {
        add(l.module, &l.name, Some(l.fields.iter().collect()));
    }
    for (h, d) in hosts.types.iter().zip(&c.types.decls) {
        let Some(h) = h else { continue };
        for (n, fields) in &h.ctors {
            if h.is_enum {
                add(h.module, &format!("{}.{}", h.name, n), None);
            } else {
                add(h.module, n, Some(fields.iter().chain(&h.loc).collect()));
            }
        }
        if matches!(d.kind, crate::elab::types::TypeKind::Record(_)) {
            add(h.module, &h.name, Some(h.fields.iter().collect()));
        }
    }
    out + ")\n\n"
}

/// The check of the types, the names of members, and the change of locations
pub fn conversions(hosts: &Hosts, c: &Checked) -> String {
    let mut out = String::new();
    if hosts.modules.is_empty() {
        return out;
    }
    out += &checks(hosts, c);
    out += "_HOST_NAMES: dict[object, str] = {\n";
    for (h, d) in hosts.types.iter().zip(&c.types.decls) {
        let (Some(h), crate::elab::types::TypeKind::Variant(cs)) = (h, &d.kind) else { continue };
        for ((n, _), x) in h.ctors.iter().zip(cs).filter(|_| h.is_enum) {
            let _ = writeln!(out, "    {}.{}.{}: {},", alias(h.module), h.name, n, py_str(&x.name));
        }
    }
    out += "}\n\n\n";
    if let Some(l) = &hosts.loc {
        let (ty, f) = (format!("{}.{}", alias(l.module), l.name), &l.fields);
        let _ = write!(
            out,
            "def _to_host(l: Loc) -> {ty}:
    return {ty}({}=l.start.line, {}=l.start.col, {}=l.end.line, {}=l.end.col)


def _of_host(l: {ty}) -> Loc:
    \"\"\"The host's locations have no offset: it is 0.\"\"\"
    return Loc(Pos(0, l.{}, l.{}), Pos(0, l.{}, l.{}))


def _host_at(x: _t.Any, field: str, loc: Loc) -> _t.Any:
    \"\"\"`at(l, x)`: x with its location set to l.\"\"\"
    if isinstance(x, tuple):
        return _t.cast(_t.Any, x)._replace(**{{field: _to_host(loc)}})
    x = _copy.copy(x)
    object.__setattr__(x, field, _to_host(loc))
    return x


",
            f[0], f[1], f[2], f[3], f[0], f[1], f[2], f[3]
        );
    }
    out
}

/// What this backend cannot do with the table
pub fn problems(c: &Checked, g: &Grammar) -> Vec<String> {
    let Some(table) = &c.output.types else { return vec![] };
    let code = crate::lower::lower(c, g, false);
    let mut out = crate::backend::host::problems(table, c, &code, "Python", "{ loc }");
    let ident = |s: &str| s.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !KEYWORDS.contains(&s);
    let hosts = hosts(c);
    for m in &hosts.modules {
        if !m.trim_start_matches('.').split('.').all(ident) {
            out.push(format!("`{}` is not the name of a Python module", m));
        }
    }
    for (what, n) in hosts.names() {
        // (A type can be in a class: `Outer.Expr`)
        if !(ident(n) || what != "field" && n.split('.').all(ident)) || what == "constructor" && !enum_member(n) && !ident(n) {
            out.push(format!("`{}` cannot be the name of a {} in Python", n, what));
        }
    }
    out
}
