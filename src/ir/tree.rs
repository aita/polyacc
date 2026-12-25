//! The dumps of `polypact ir`: an `Ir` as a generic tree, written as an S-expression (the
//! project's conventions, as in `to_sexp`) or as JSON. Both come from the same `Tree`, so they
//! hold the same data; neither is a stable interface (the Rust types in `ir` are).
//!
//! | Tree                         | S-expression          | JSON                        |
//! |------------------------------|-----------------------|-----------------------------|
//! | `Null` (an absent `Option`)  | `None`                | `null`                      |
//! | `Bool`, `Int`, `Float`, `Str`| `true`, `12`, `1.5`, `"a\n"` | `true`, `12`, `1.5`, `"a\n"` |
//! | `List`                       | `[a b]`               | `[a, b]`                    |
//! | `Record` (a struct)          | `{Name :field v}`     | `{"field": v}`              |
//! | `Variant` without fields     | `Name`                | `"Name"`                    |
//! | `Variant` with fields        | `(Name :field v)`     | `{"k": "Name", "field": v}` |

use super::*;
use crate::interp::{Json, Layout};

/// A generic tree of data.
#[derive(Clone, Debug, PartialEq)]
pub enum Tree {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(Vec<Tree>),
    /// A struct: its type name and its fields
    Record(String, Vec<(String, Tree)>),
    /// An enum value: its variant name and fields
    Variant(String, Vec<(String, Tree)>),
}

fn rec(name: &str, fields: Vec<(&str, Tree)>) -> Tree {
    Tree::Record(name.to_string(), fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn var(name: &str, fields: Vec<(&str, Tree)>) -> Tree {
    Tree::Variant(name.to_string(), fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn int(n: usize) -> Tree {
    Tree::Int(n as i64)
}

fn s(x: &str) -> Tree {
    Tree::Str(x.to_string())
}

fn opt<T>(x: &Option<T>, f: impl Fn(&T) -> Tree) -> Tree {
    x.as_ref().map_or(Tree::Null, f)
}

fn list<T>(xs: &[T], f: impl Fn(&T) -> Tree) -> Tree {
    Tree::List(xs.iter().map(f).collect())
}

fn ints<T: Copy + TryInto<i64>>(xs: &[T]) -> Tree {
    Tree::List(xs.iter().map(|&x| Tree::Int(x.try_into().unwrap_or(i64::MAX))).collect())
}

fn strs(xs: &[String]) -> Tree {
    list(xs, |x| s(x))
}

fn ty(t: &Type) -> Tree {
    match t {
        Type::Int => var("Int", vec![]),
        Type::Float => var("Float", vec![]),
        Type::Bool => var("Bool", vec![]),
        Type::String => var("String", vec![]),
        Type::Loc => var("Loc", vec![]),
        Type::Unit => var("Unit", vec![]),
        Type::Named(id) => var("Named", vec![("id", int(*id))]),
        Type::List(x) => var("List", vec![("elem", ty(x))]),
        Type::Option(x) => var("Option", vec![("elem", ty(x))]),
        Type::Tuple(xs) => var("Tuple", vec![("elems", list(xs, ty))]),
        Type::Map(k, v) => var("Map", vec![("key", ty(k)), ("value", ty(v))]),
    }
}

fn field(f: &Field) -> Tree {
    rec("Field", vec![("name", opt(&f.name, |n| s(n))), ("ty", ty(&f.ty))])
}

fn symbol(x: &Symbol) -> Tree {
    match x {
        Symbol::T(t) => var("T", vec![("id", int(*t))]),
        Symbol::N(n) => var("N", vec![("id", int(*n))]),
    }
}

fn nesting(x: &Nesting) -> Tree {
    rec("Nesting", vec![("adds", Tree::Bool(x.adds)), ("of", list(&x.of, |j| int(*j)))])
}

fn user_action(u: &UserAction) -> Tree {
    rec(
        "UserAction",
        vec![
            ("rule", int(u.rule)),
            ("alt", int(u.alt)),
            (
                "slots",
                list(&u.slots, |sl| match sl {
                    Slot::Rhs(i) => var("Rhs", vec![("pos", int(*i))]),
                    Slot::Inline(inner) => var("Inline", vec![("action", user_action(inner))]),
                }),
            ),
            ("range", Tree::List(vec![int(u.range.0), int(u.range.1)])),
        ],
    )
}

fn prod_action(a: &ProdAction) -> Tree {
    match a {
        ProdAction::Accept => var("Accept", vec![]),
        ProdAction::OptNone => var("OptNone", vec![]),
        ProdAction::OptSome => var("OptSome", vec![]),
        ProdAction::ListEmpty => var("ListEmpty", vec![]),
        ProdAction::ListFreeze => var("ListFreeze", vec![]),
        ProdAction::Identity => var("Identity", vec![]),
        ProdAction::BuilderNil => var("BuilderNil", vec![]),
        ProdAction::BuilderSingle => var("BuilderSingle", vec![]),
        ProdAction::BuilderCons { list, elem } => var("BuilderCons", vec![("list", int(*list)), ("elem", int(*elem))]),
        ProdAction::User(u) => var("User", vec![("action", user_action(u))]),
    }
}

/// An expression: `(Kind :ty T ...)`
pub fn expr(e: &Expr) -> Tree {
    let b = |x: &Expr| expr(x);
    let many = |xs: &[Expr]| list(xs, expr);
    let (name, mut fields): (&str, Vec<(&str, Tree)>) = match &e.kind {
        ExprKind::Slot(i) => ("Slot", vec![("slot", int(*i))]),
        ExprKind::Local(x) => ("Local", vec![("name", s(x))]),
        ExprKind::Int(n) => ("Int", vec![("value", Tree::Int(*n))]),
        ExprKind::Float(f) => ("Float", vec![("value", Tree::Float(*f))]),
        ExprKind::Str(x) => ("Str", vec![("value", s(x))]),
        ExprKind::Bool(v) => ("Bool", vec![("value", Tree::Bool(*v))]),
        ExprKind::Unit => ("Unit", vec![]),
        ExprKind::Ctor { ty, ctor, args } => ("Ctor", vec![("type", int(*ty)), ("ctor", int(*ctor)), ("args", many(args))]),
        ExprKind::Record { ty, fields } => ("Record", vec![("type", int(*ty)), ("fields", many(fields))]),
        ExprKind::Field { expr: x, ty, field } => ("Field", vec![("expr", b(x)), ("type", int(*ty)), ("field", int(*field))]),
        ExprKind::Tuple(xs) => ("Tuple", vec![("items", many(xs))]),
        ExprKind::List(xs) => ("List", vec![("items", many(xs))]),
        ExprKind::Cons(h, t) => ("Cons", vec![("head", b(h)), ("tail", b(t))]),
        ExprKind::Append(x, y) => ("Append", vec![("left", b(x)), ("right", b(y))]),
        ExprKind::None => ("None", vec![]),
        ExprKind::Some(x) => ("Some", vec![("value", b(x))]),
        ExprKind::Call(c, args) => {
            let callee = match c {
                Callee::Builtin(n) => var("Builtin", vec![("name", s(n))]),
                Callee::Extern(i) => var("Extern", vec![("id", int(*i))]),
                Callee::Function(i) => var("Function", vec![("id", int(*i))]),
                Callee::Operation { effect, op } => var("Operation", vec![("effect", int(*effect)), ("op", int(*op))]),
                Callee::Report(l) => var("Report", vec![("level", s(l))]),
            };
            ("Call", vec![("callee", callee), ("args", many(args))])
        }
        ExprKind::Let(p, x, y) => ("Let", vec![("pat", pat(p)), ("value", b(x)), ("body", b(y))]),
        ExprKind::If(c, t, f) => ("If", vec![("cond", b(c)), ("then", b(t)), ("else", b(f))]),
        ExprKind::Match(x, arms) => (
            "Match",
            vec![
                ("scrutinee", b(x)),
                ("arms", list(arms, |a| rec("Arm", vec![("pat", pat(&a.pat)), ("guard", opt(&a.guard, expr)), ("body", expr(&a.body))]))),
            ],
        ),
        ExprKind::Binary(op, x, y) => ("Binary", vec![("op", s(op)), ("left", b(x)), ("right", b(y))]),
        ExprKind::Not(x) => ("Not", vec![("expr", b(x))]),
        ExprKind::Unary(op, x) => ("Unary", vec![("op", s(op)), ("expr", b(x))]),
        ExprKind::Fail(m, l) => ("Fail", vec![("message", b(m)), ("loc", b(l))]),
        ExprKind::Loc(sl) => ("Loc", vec![("slot", opt(sl, |i| int(*i)))]),
    };
    fields.insert(0, ("ty", ty(&e.ty)));
    var(name, fields)
}

/// A pattern: `(Kind ...)`
pub fn pat(p: &Pat) -> Tree {
    let many = |xs: &[Pat]| list(xs, pat);
    match p {
        Pat::Wild => var("Wild", vec![]),
        Pat::Var(x) => var("Var", vec![("name", s(x))]),
        Pat::Int(n) => var("Int", vec![("value", Tree::Int(*n))]),
        Pat::Str(x) => var("Str", vec![("value", s(x))]),
        Pat::Bool(v) => var("Bool", vec![("value", Tree::Bool(*v))]),
        Pat::Unit => var("Unit", vec![]),
        Pat::Tuple(xs) => var("Tuple", vec![("items", many(xs))]),
        Pat::Ctor { ty, ctor, args } => var("Ctor", vec![("type", int(*ty)), ("ctor", int(*ctor)), ("args", many(args))]),
        Pat::Record { ty, fields } => var("Record", vec![("type", int(*ty)), ("fields", many(fields))]),
        Pat::Nil => var("Nil", vec![]),
        Pat::Cons(h, t) => var("Cons", vec![("head", pat(h)), ("tail", pat(t))]),
        Pat::None => var("None", vec![]),
        Pat::Some(x) => var("Some", vec![("value", pat(x))]),
        Pat::As(x, q) => var("As", vec![("name", s(x)), ("pat", pat(q))]),
    }
}

fn comb(c: &Comb) -> Tree {
    rec("Comb", vec![("base", ints(&c.base)), ("check", ints(&c.check)), ("value", ints(&c.value))])
}

fn pairs<A: Copy + TryInto<i64>, B: Copy + TryInto<i64>>(xs: &[(A, B)]) -> Tree {
    list(xs, |&(a, b)| Tree::List(vec![Tree::Int(a.try_into().unwrap_or(i64::MAX)), Tree::Int(b.try_into().unwrap_or(i64::MAX))]))
}

fn table(t: &Table) -> Tree {
    rec(
        "Table",
        vec![
            ("num_states", int(t.num_states)),
            ("start_states", ints(&t.start_states)),
            ("reducing", int(t.reducing)),
            ("productions", ints(&t.productions)),
            ("action", list(&t.action, |row| pairs(row))),
            ("goto", list(&t.goto, |row| pairs(row))),
            ("action_comb", comb(&t.action_comb)),
            ("goto_comb", comb(&t.goto_comb)),
            ("glr_extra", list(&t.glr_extra, |((st, tm), codes)| Tree::List(vec![int(*st), int(*tm), ints(codes)]))),
            ("state_symbol", list(&t.state_symbol, |x| opt(x, symbol))),
            ("state_items", list(&t.state_items, |row| pairs(row))),
            (
                "errors",
                rec(
                    "ErrorTable",
                    vec![
                        ("categories", list(&t.errors.categories, |x| rec("Category", vec![("name", s(&x.name)), ("terminals", ints(&x.terminals))]))),
                        ("expects", list(&t.errors.expects, |x| ints(x))),
                        ("ctx", strs(&t.errors.ctx)),
                        ("bracket", ints(&t.errors.bracket)),
                        ("inside", ints(&t.errors.inside)),
                    ],
                ),
            ),
            (
                "classify",
                list(&t.classify, |row| {
                    list(row, |(k, step)| {
                        let step = match step {
                            Classify::Reduce(p) => var("Reduce", vec![("production", int(*p))]),
                            Classify::Guards(ys) => var("Guards", vec![("tries", list(ys, |y| rec("Try", vec![("terminal", int(y.terminal)), ("probe", Tree::Bool(y.probe))])))]),
                        };
                        Tree::List(vec![int(*k), step])
                    })
                }),
            ),
        ],
    )
}

fn convert(c: &Convert) -> Tree {
    match c {
        Convert::Identity => var("Identity", vec![]),
        Convert::Builtin(n) => var("Builtin", vec![("name", s(n))]),
        Convert::Extern(i) => var("Extern", vec![("id", int(*i))]),
        Convert::Expr(e) => var("Expr", vec![("expr", expr(e))]),
    }
}

fn lexer(l: &Lexer) -> Tree {
    rec(
        "Lexer",
        vec![
            ("byte_class", ints(&l.byte_class)),
            ("num_classes", int(l.num_classes)),
            ("trans", list(&l.trans, |row| ints(row))),
            ("ranges", list(&l.ranges, |row| list(row, |&(lo, hi, to)| Tree::List(vec![int(lo as usize), int(hi as usize), int(to)])))),
            ("accept", ints(&l.accept)),
            ("accept_pattern", list(&l.accept_pattern, |x| opt(x, |p| int(*p)))),
            (
                "patterns",
                list(&l.patterns, |p| {
                    let target = match p.target {
                        PatternTarget::Token(t) => var("Token", vec![("terminal", int(t))]),
                        PatternTarget::Skip(k) => var("Skip", vec![("kept", opt(&k, |k| int(*k)))]),
                    };
                    let step = match p.step {
                        Step::Stay => var("Stay", vec![]),
                        Step::Leave => var("Leave", vec![]),
                        Step::Enter(c) => var("Enter", vec![("context", int(c))]),
                    };
                    rec(
                        "Pattern",
                        vec![("target", target), ("priority", int(p.priority as usize)), ("context", int(p.context)), ("step", step), ("convert", opt(&p.convert, convert))],
                    )
                }),
            ),
            ("starts", list(&l.starts, |x| opt(x, |p| int(*p)))),
        ],
    )
}

/// The tree of an `Ir`. Field names are those of the Rust types.
pub fn to_tree(ir: &Ir) -> Tree {
    rec(
        "Ir",
        vec![
            ("version", int(ir.version as usize)),
            ("name", s(&ir.name)),
            ("module", s(&ir.module)),
            ("glr", Tree::Bool(ir.glr)),
            ("repair", Tree::Bool(ir.repair)),
            (
                "types",
                list(&ir.types, |d| {
                    let kind = match &d.kind {
                        TypeDefKind::Variant(cs) => var(
                            "Variant",
                            vec![("ctors", list(cs, |c| rec("CtorDef", vec![("name", s(&c.name)), ("fields", list(&c.fields, field)), ("labeled", Tree::Bool(c.labeled)), ("own_loc", opt(&c.own_loc, |&j| int(j)))])))],
                        ),
                        TypeDefKind::Record(fs) => var("Record", vec![("fields", list(fs, field))]),
                    };
                    rec("TypeDef", vec![("name", s(&d.name)), ("kind", kind), ("builtin", Tree::Bool(d.builtin)), ("is_enum", Tree::Bool(d.is_enum))])
                }),
            ),
            ("syntax_error_type", int(ir.syntax_error_type)),
            ("diagnostic_type", opt(&ir.diagnostic_type, |t| int(*t))),
            (
                "diagnostics",
                list(&ir.diagnostics, |d| {
                    rec("DiagnosticDef", vec![("name", s(&d.name)), ("kebab", s(&d.kebab)), ("code", opt(&d.code, |c| s(c))), ("ctor", int(d.ctor))])
                }),
            ),
            (
                "terminals",
                list(&ir.terminals, |t| {
                    rec(
                        "Terminal",
                        vec![
                            ("name", s(&t.name)),
                            ("ident", s(&t.ident)),
                            ("ty", ty(&t.ty)),
                            ("has_value", Tree::Bool(t.has_value)),
                            ("token", opt(&t.token, |k| int(*k))),
                            ("token_name", opt(&t.token_name, |n| s(n))),
                            ("literal", opt(&t.literal, |n| s(n))),
                            ("convert", opt(&t.convert, convert)),
                            ("external", Tree::Bool(t.external)),
                            ("guard", opt(&t.guard, |k| int(*k))),
                        ],
                    )
                }),
            ),
            (
                "nonterminals",
                list(&ir.nonterminals, |n| {
                    let kind = match &n.kind {
                        NonterminalKind::Rule(r) => var("Rule", vec![("rule", int(*r))]),
                        NonterminalKind::Macro(m) => var("Macro", vec![("name", s(m))]),
                        NonterminalKind::Builder => var("Builder", vec![]),
                        NonterminalKind::Start(r) => var("Start", vec![("rule", int(*r))]),
                    };
                    rec("Nonterminal", vec![("name", s(&n.name)), ("display", s(&n.display)), ("ty", ty(&n.ty)), ("kind", kind)])
                }),
            ),
            (
                "productions",
                list(&ir.productions, |p| {
                    rec("Production", vec![("lhs", int(p.lhs)), ("rhs", list(&p.rhs, symbol)), ("action", prod_action(&p.action)), ("prefer", Tree::Bool(p.prefer)), ("nesting", opt(&p.nesting, nesting))])
                }),
            ),
            (
                "rules",
                list(&ir.rules, |r| {
                    rec(
                        "Rule",
                        vec![
                            ("name", s(&r.name)),
                            ("display", opt(&r.display, |d| s(d))),
                            ("ty", ty(&r.ty)),
                            ("inline", Tree::Bool(r.inline)),
                            ("alts", list(&r.alts, |a| rec("Alt", vec![("action", expr(&a.action)), ("effects", ints(&a.effects))]))),
                            ("check", opt(&r.check, |f| int(*f))),
                        ],
                    )
                }),
            ),
            (
                "starts",
                list(&ir.starts, |st| {
                    rec(
                        "Start",
                        vec![("rule", int(st.rule)), ("name", s(&st.name)), ("nonterminal", int(st.nonterminal)), ("ty", ty(&st.ty)), ("check", opt(&st.check, |f| int(*f)))],
                    )
                }),
            ),
            ("features", list(&ir.features, |f| rec("Feature", vec![("name", s(&f.name)), ("values", strs(&f.values))]))),
            ("strides", ints(&ir.strides)),
            (
                "configs",
                list(&ir.configs, |c| rec("Config", vec![("values", ints(&c.values)), ("table", int(c.table)), ("lexer", opt(&c.lexer, |l| int(*l)))])),
            ),
            ("lexer_varies", Tree::Bool(ir.lexer_varies)),
            ("lexers", list(&ir.lexers, lexer)),
            ("contexts", list(&ir.contexts, |c| rec("Context", vec![("name", s(&c.name)), ("shown", s(&c.shown))]))),
            ("kept", list(&ir.kept, |k| rec("KeptSkip", vec![("name", s(&k.name)), ("ident", s(&k.ident)), ("kind", int(k.kind))]))),
            ("tables", list(&ir.tables, table)),
            ("repair_tables", rec("RepairTables", vec![("terminals", ints(&ir.repair_tables.terminals)), ("nonterminals", pairs(&ir.repair_tables.nonterminals)), ("brackets", ints(&ir.repair_tables.brackets))])),
            ("externs", list(&ir.externs, |e| rec("Extern", vec![("name", s(&e.name)), ("params", list(&e.params, ty)), ("ret", ty(&e.ret))]))),
            (
                "functions",
                list(&ir.functions, |f| {
                    rec(
                        "Function",
                        vec![
                            ("name", s(&f.name)),
                            ("params", list(&f.params, |(n, t)| Tree::List(vec![s(n), ty(t)]))),
                            ("ret", ty(&f.ret)),
                            ("reports", Tree::Bool(f.reports)),
                            ("body", expr(&f.body)),
                        ],
                    )
                }),
            ),
            (
                "effects",
                list(&ir.effects, |e| {
                    let op = |o: &Operation| rec("Operation", vec![("name", s(&o.name)), ("params", list(&o.params, ty)), ("ret", ty(&o.ret))]);
                    rec("Effect", vec![("name", s(&e.name)), ("operations", list(&e.operations, op)), ("handler", opt(&e.handler, |h| int(*h)))])
                }),
            ),
            (
                "handlers",
                list(&ir.handlers, |h| {
                    let clause = |c: &Clause| rec("Clause", vec![("params", strs(&c.params)), ("body", expr(&c.body)), ("keeps_state", Tree::Bool(c.keeps_state))]);
                    rec(
                        "Handler",
                        vec![
                            ("name", s(&h.name)),
                            ("effect", int(h.effect)),
                            ("state", s(&h.state)),
                            ("ty", ty(&h.ty)),
                            ("init", expr(&h.init)),
                            ("clauses", list(&h.clauses, clause)),
                        ],
                    )
                }),
            ),
            (
                "guards",
                list(&ir.guards, |g| rec("Guard", vec![("terminal", int(g.terminal)), ("token", int(g.token)), ("expr", expr(&g.expr)), ("effects", ints(&g.effects))])),
            ),
            (
                "locales",
                list(&ir.locales, |l| rec("Locale", vec![("name", s(&l.name)), ("messages", list(&l.messages, |m| strs(&[m.0.clone(), m.1.clone()])))])),
            ),
            (
                "dialects",
                opt(&ir.dialects, |d| {
                    let condition = |w: &Condition| rec("Condition", vec![("what", s(&w.what)), ("text", s(&w.text)), ("holds", list(&w.holds, |h| Tree::Bool(*h)))]);
                    rec(
                        "Dialects",
                        vec![
                            ("conditions", list(&d.conditions, condition)),
                            ("productions", list(&d.productions, |p| ints(&[p.0, p.1]))),
                            ("terminals", ints(&d.terminals)),
                            ("skips", list(&d.skips, |x| ints(x))),
                            ("tries", list(&d.tries, |t| ints(t))),
                        ],
                    )
                }),
            ),
        ],
    )
}

// ---------------- Writing ----------------

/// A string as `to_sexp` writes it
pub fn sexp_str(x: &str) -> String {
    let mut out = String::from("\"");
    for ch in x.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c as u32 == 0x7F => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A float as `to_sexp` writes it: always with a `.`, an exponent, `inf` or `nan`
fn sexp_float(f: f64) -> String {
    if f.is_nan() {
        "nan".into()
    } else if f.is_infinite() {
        if f > 0.0 { "inf".into() } else { "-inf".into() }
    } else {
        format!("{:?}", f)
    }
}

impl Tree {
    fn flat_sexp(&self, out: &mut String) {
        let seq = |items: &[(String, Tree)], out: &mut String| {
            for (k, v) in items {
                out.push_str(" :");
                out.push_str(k);
                out.push(' ');
                v.flat_sexp(out);
            }
        };
        match self {
            Tree::Null => out.push_str("None"),
            Tree::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Tree::Int(n) => out.push_str(&n.to_string()),
            Tree::Float(f) => out.push_str(&sexp_float(*f)),
            Tree::Str(x) => out.push_str(&sexp_str(x)),
            Tree::List(xs) => {
                out.push('[');
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        out.push(' ');
                    }
                    x.flat_sexp(out);
                }
                out.push(']');
            }
            Tree::Record(n, fs) => {
                out.push('{');
                out.push_str(n);
                seq(fs, out);
                out.push('}');
            }
            // A bare name, unless it would read as an atom (`None` is Null, as `(None)` is the variant)
            Tree::Variant(n, fs) if fs.is_empty() && !matches!(n.as_str(), "None" | "true" | "false" | "inf" | "nan") => out.push_str(n),
            Tree::Variant(n, fs) => {
                out.push('(');
                out.push_str(n);
                seq(fs, out);
                out.push(')');
            }
        }
    }

    /// The tree as an S-expression, laid out by `interp::pretty_with`
    pub fn sexp(&self, l: &Layout) -> String {
        let mut out = String::new();
        self.flat_sexp(&mut out);
        crate::interp::pretty_with(&out, l)
    }

    /// The tree as JSON
    pub fn to_json(&self) -> Json {
        let obj = |fs: &[(String, Tree)]| fs.iter().map(|(k, v)| (k.clone(), v.to_json())).collect::<Vec<_>>();
        match self {
            Tree::Null => Json::Null,
            Tree::Bool(b) => Json::Bool(*b),
            Tree::Int(n) => Json::Int(*n),
            Tree::Float(f) => Json::Float(*f),
            Tree::Str(x) => Json::Str(x.clone()),
            Tree::List(xs) => Json::Array(xs.iter().map(Tree::to_json).collect()),
            Tree::Record(_, fs) => Json::Object(obj(fs)),
            Tree::Variant(n, fs) if fs.is_empty() => Json::Str(n.clone()),
            Tree::Variant(n, fs) => {
                let mut o = vec![("k".to_string(), Json::Str(n.clone()))];
                o.extend(obj(fs));
                Json::Object(o)
            }
        }
    }

    /// The tree as JSON, laid out by `l`
    pub fn json(&self, l: &Layout) -> String {
        self.to_json().pretty_with(l)
    }

    /// Read an S-expression written by `sexp` back
    pub fn parse_sexp(text: &str) -> Result<Tree, String> {
        let cs: Vec<char> = text.chars().collect();
        let mut i = 0;
        let t = parse(&cs, &mut i)?;
        skip_ws(&cs, &mut i);
        if i < cs.len() {
            return Err(format!("unexpected text at character {}", i));
        }
        Ok(t)
    }
}

fn skip_ws(cs: &[char], i: &mut usize) {
    while *i < cs.len() && cs[*i].is_whitespace() {
        *i += 1;
    }
}

fn atom(cs: &[char], i: &mut usize) -> String {
    let start = *i;
    while *i < cs.len() && !cs[*i].is_whitespace() && !"()[]{}\"".contains(cs[*i]) {
        *i += 1;
    }
    cs[start..*i].iter().collect()
}

fn fields(cs: &[char], i: &mut usize, close: char) -> Result<Vec<(String, Tree)>, String> {
    let mut out = Vec::new();
    loop {
        skip_ws(cs, i);
        if cs.get(*i) == Some(&close) {
            *i += 1;
            return Ok(out);
        }
        let k = atom(cs, i);
        let Some(k) = k.strip_prefix(':') else { return Err(format!("expected `:field` at character {}", i)) };
        out.push((k.to_string(), parse(cs, i)?));
    }
}

fn parse(cs: &[char], i: &mut usize) -> Result<Tree, String> {
    skip_ws(cs, i);
    let Some(&c) = cs.get(*i) else { return Err("unexpected end".into()) };
    match c {
        '[' => {
            *i += 1;
            let mut xs = Vec::new();
            loop {
                skip_ws(cs, i);
                if cs.get(*i) == Some(&']') {
                    *i += 1;
                    return Ok(Tree::List(xs));
                }
                xs.push(parse(cs, i)?);
            }
        }
        '(' | '{' => {
            *i += 1;
            let name = atom(cs, i);
            let fs = fields(cs, i, if c == '(' { ')' } else { '}' })?;
            Ok(if c == '(' { Tree::Variant(name, fs) } else { Tree::Record(name, fs) })
        }
        '"' => {
            *i += 1;
            let mut out = String::new();
            loop {
                let Some(&ch) = cs.get(*i) else { return Err("unterminated string".into()) };
                *i += 1;
                match ch {
                    '"' => return Ok(Tree::Str(out)),
                    '\\' => {
                        let e = cs.get(*i).copied().unwrap_or(' ');
                        *i += 1;
                        match e {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            'u' => {
                                // \u{hex}
                                let start = *i + 1;
                                while *i < cs.len() && cs[*i] != '}' {
                                    *i += 1;
                                }
                                let hex: String = cs[start..*i].iter().collect();
                                *i += 1;
                                out.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}'));
                            }
                            e => out.push(e),
                        }
                    }
                    ch => out.push(ch),
                }
            }
        }
        _ => {
            let a = atom(cs, i);
            Ok(match a.as_str() {
                "None" => Tree::Null,
                "true" => Tree::Bool(true),
                "false" => Tree::Bool(false),
                "inf" => Tree::Float(f64::INFINITY),
                "-inf" => Tree::Float(f64::NEG_INFINITY),
                "nan" => Tree::Float(f64::NAN),
                _ if a.starts_with(|c: char| c == '-' || c.is_ascii_digit()) => {
                    if a.contains(['.', 'e', 'E']) {
                        Tree::Float(a.parse().map_err(|_| format!("bad number `{}`", a))?)
                    } else {
                        Tree::Int(a.parse().map_err(|_| format!("bad number `{}`", a))?)
                    }
                }
                "" => return Err(format!("unexpected `{}` at character {}", c, i)),
                _ => Tree::Variant(a, vec![]),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sexp_round_trip() {
        let t = rec(
            "Ir",
            vec![
                ("name", s("a \"b\"\n\u{1}")),
                ("xs", ints(&[1i64, -2, 3])),
                ("f", Tree::Float(1.5)),
                ("e", var("Unit", vec![])),
                ("p", var("None", vec![])),
                ("v", var("Named", vec![("id", int(3))])),
                ("n", Tree::Null),
            ],
        );
        for indent in [0, 2, 4] {
            for width in [20, 40, 100] {
                let l = Layout { width, indent, fill: true };
                assert_eq!(Tree::parse_sexp(&t.sexp(&l)).unwrap(), t, "indent {} width {}", indent, width);
            }
        }
    }
}
