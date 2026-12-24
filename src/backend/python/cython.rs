//! The Cython half of the Python output (`polypact build --target python --cython`): the source of an
//! extension module with a typed class for each class of the grammar, and the lexer, the parsing loop,
//! the actions and the functions in C. The template is speedups.pyx; this fills in what depends on the
//! grammar.
//!
//! An action that only builds values (`{ Binop { op: o, lhs: a, rhs: b } }`), as most do, becomes data
//! for the stack machine `ty_run` of the template; the others and the `fn`s become Cython functions,
//! which `body` prints as it does the Python ones.

use super::body::{cython_action, cython_function, cython_guards, is_function, shape, simple, Simple, CYTHON};
use super::types::Cx;
use super::{py_str, tuple_body, RUNTIME};
use crate::backend::snake_case;
use crate::elab::Checked;
use crate::emit::{flow, nest, Def, Exit, Place, Plan, Stm, Value};
use crate::grammar::{GSym, FIRST_TOKEN};
use crate::ir::code::*;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write;

const TEMPLATE: &str = include_str!("speedups.pyx");

/// The name of the extension module
pub fn extension(c: &Checked) -> String {
    format!("_polypact_{}", snake_case(&c.name))
}

/// What the generated code refers to: the classes `T<i>` and the constants
pub struct Cython {
    /// The constructors and records (constructor 0) with a class, and their indexes
    classes: Vec<(usize, usize)>,
    index: HashMap<(usize, usize), usize>,
    /// Python expressions over `ns`, the globals of the module
    consts: RefCell<Vec<String>>,
    const_index: RefCell<HashMap<String, usize>>,
    /// The numbers of fields for which `node<n>` is called
    arities: RefCell<BTreeSet<usize>>,
    /// The functions for which `located_<i>` is called: `fn_<i>`, with the errors of externs at a location
    pub located: RefCell<BTreeSet<usize>>,
}

impl Cython {
    fn new(x: &Cx) -> Self {
        let mut classes = Vec::new();
        for (i, d) in x.types().defs.iter().enumerate() {
            match &d.kind {
                _ if x.is_syntax_error(i) || d.is_enum => {}
                TypeDefKind::Variant(cs) => classes.extend((0..cs.len()).map(|k| (i, k))),
                TypeDefKind::Record(_) => classes.push((i, 0)),
            }
        }
        let index = classes.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        Cython { classes, index, consts: Default::default(), const_index: Default::default(), arities: Default::default(), located: Default::default() }
    }

    pub fn class(&self, key: (usize, usize)) -> String {
        format!("T{}", self.index[&key])
    }

    /// The index of a constant
    pub fn constant(&self, expr: String) -> usize {
        *self.const_index.borrow_mut().entry(expr.clone()).or_insert_with(|| {
            self.consts.borrow_mut().push(expr);
            self.consts.borrow().len() - 1
        })
    }

    /// The expression that builds a node in a Cython function
    pub fn node(&self, key: (usize, usize), fields: impl Iterator<Item = String>) -> String {
        let fields: Vec<String> = fields.map(|f| format!(", {}", f)).collect();
        self.arities.borrow_mut().insert(fields.len());
        format!("node{}(a, {}{})", fields.len(), self.index[&key], fields.concat())
    }
}

/// The code of an action for `ty_run`
struct Coder<'a> {
    x: &'a Cx<'a>,
    cy: &'a Cython,
    f: &'a Fun,
    plan: &'a Plan<'a>,
    /// Where on the stack the values are that have a name
    named: HashMap<VarId, usize>,
    code: String,
    depth: usize,
    max: usize,
}

impl<'a> Coder<'a> {
    /// The code and the stack that it takes. None if `ty_run` cannot do it
    fn action(x: &'a Cx<'a>, cy: &'a Cython, f: &'a Fun) -> Option<(String, usize)> {
        let plan = nest(&x.p.code, f, &CYTHON.or_flat());
        let mut coder = Coder { x, cy, f, plan: &plan, named: HashMap::new(), code: String::new(), depth: 0, max: 0 };
        for s in flow(f, &plan, &CYTHON, Exit::Return, &|_| false) {
            match s {
                Stm::Let(v, op) => {
                    let at = coder.depth;
                    coder.op(op)?;
                    coder.named.insert(v, at);
                }
                Stm::Return(Some(Value::Op(op))) => coder.op(op)?,
                Stm::Return(Some(Value::Atom(a))) => coder.atom(a)?,
                _ => return None,
            }
        }
        coder.code.push_str("TY_RETURN,0");
        Some((coder.code, coder.max))
    }

    /// An operation that takes `pop` values from the stack and pushes one
    fn push(&mut self, op: &str, arg: usize, pop: usize) {
        let _ = write!(self.code, "{},{}, ", op, arg);
        self.depth = self.depth + 1 - pop;
        self.max = self.max.max(self.depth);
    }

    fn atoms<'o>(&mut self, xs: impl IntoIterator<Item = &'o Atom>) -> Option<usize> {
        let mut n = 0;
        for a in xs {
            self.atom(a)?;
            n += 1;
        }
        Some(n)
    }

    fn atom(&mut self, a: &Atom) -> Option<()> {
        match a {
            Atom::Here => self.push("TY_LOC", 0, 0),
            Atom::RhsLoc(j) => self.push("TY_SYM_LOC", *j, 0),
            Atom::Lit(Lit::Nil(_)) => self.push("TY_LIST", 0, 0),
            Atom::Lit(l) => {
                let k = self.cy.constant(self.x.host_literal(l)?);
                self.push("TY_CONST", k, 0);
            }
            Atom::Var(v) => {
                if let Some(at) = self.named.get(v) {
                    let at = *at;
                    self.push("TY_LOAD", at, 0);
                    return Some(());
                }
                let plan = self.plan;
                match plan.def(*v) {
                    Def::Param => match self.f.params.iter().find(|p| p.var == *v)?.source {
                        ParamSource::Rhs(j) => self.push("TY_SLOT", j, 0),
                        _ => return None,
                    },
                    Def::Op(op) if plan.place(*v) == Place::InPlace => self.op(op)?,
                    _ => return None,
                }
            }
        }
        Some(())
    }

    fn op(&mut self, op: &Op) -> Option<()> {
        match op {
            Op::Ctor { ty, ctor, .. } => {
                let n = self.atoms(op.atoms())?;
                self.push("TY_NODE", self.cy.index[&(*ty, *ctor)], n);
            }
            Op::Record { ty, fields } if !self.x.is_syntax_error(*ty) => {
                let n = self.atoms(fields)?;
                self.push("TY_NODE", self.cy.index[&(*ty, 0)], n);
            }
            Op::Tuple(xs) => {
                let n = self.atoms(xs)?;
                self.push("TY_TUPLE", n, n);
            }
            Op::List(xs) => {
                let n = self.atoms(xs)?;
                self.push("TY_LIST", n, n);
            }
            Op::Prepend(xs, rest) => {
                self.atoms(xs.iter().chain([rest]))?;
                xs.iter().for_each(|_| self.push("TY_PREPEND", 0, 2));
            }
            Op::Prim(Prim::Append, xs) => {
                self.atoms(xs)?;
                self.push("TY_APPEND", 0, 2);
            }
            Op::Prim(Prim::Reverse, xs) => {
                self.atoms(xs)?;
                self.push("TY_REVERSE", 0, 1);
            }
            // (`Some(x)` is x)
            Op::Some(x) if !self.x.has_some => self.atom(x)?,
            Op::RangeLoc { lo, hi } => {
                self.push("TY_RANGE", *lo, 0);
                let _ = write!(self.code, "{},0, ", hi);
            }
            _ => return None,
        }
        Some(())
    }
}

/// A C array
fn table(ty: &str, name: &str, xs: &[String]) -> String {
    let mut o = format!("    static {} {}[] = {{", ty, name);
    for chunk in xs.chunks(20) {
        let _ = write!(o, "\n        {},", chunk.join(", "));
    }
    if xs.is_empty() {
        o.push('0');
    }
    o.push_str("\n    };\n");
    o
}

/// The source of the extension module, and the fingerprint that tells the module it belongs to it
pub fn generate(x: &Cx) -> (String, String) {
    let (c, g) = (x.p.c, x.p.g);
    let types = &x.p.names.types;
    let cy = Cython::new(x);
    let mut all = x.types().clone();

    // Classes: the base class of each variant type, then a class for each constructor and record
    let is_variant = |d: &TypeDef| matches!(d.kind, TypeDefKind::Variant(_)) && !d.is_enum;
    let bases: Vec<usize> = all.defs.iter().enumerate().filter(|(i, d)| !x.is_syntax_error(*i) && is_variant(d)).map(|(i, _)| i).collect();
    let mut classes = String::new();
    for (i, id) in bases.iter().enumerate() {
        let _ = write!(classes, "cdef class T{}(Node):  # {}\n    pass\n\n\n", cy.classes.len() + i, types[*id].name);
    }
    let mut listed = Vec::new();
    let mut infos = Vec::new();
    for (i, &(id, k)) in cy.classes.iter().enumerate() {
        let (name, fields) = x.class((id, k));
        let auto = types[id].ctors.get(k).is_some_and(|c| c.auto_loc.is_some());
        let base = bases.iter().position(|b| *b == id).map_or("Node".to_string(), |b| format!("T{}", cy.classes.len() + b));
        let slots: Vec<String> = (0..fields.len()).map(|j| format!("f{}", j)).collect();
        let body = if slots.is_empty() { "pass".to_string() } else { format!("cdef object {}", slots.join(", ")) };
        let _ = write!(classes, "@cython.trashcan(True)\ncdef class T{}({}):  # {}({})\n    {}\n\n\n", i, base, name, fields.join(", "), body);
        listed.push(format!("({}, T{})", py_str(name), i));
        let open = x.open[all.intern(Type::Named(id)).index()];
        infos.push(format!("{{0, {}, {}, {}}}", fields.len(), fields.len() - auto as usize, !open as u8));
    }
    for (i, id) in bases.iter().enumerate() {
        listed.push(format!("({}, T{})", py_str(&types[*id].name), cy.classes.len() + i));
    }
    let leaves: Vec<String> = all.defs.iter().zip(types).filter(|(d, _)| d.is_enum).map(|(_, t)| py_str(&t.name)).collect();
    let _ = write!(classes, "# The classes of the module they stand for, and its enums\ncdef tuple CLASSES = ({})\n", tuple_body(&listed));
    let _ = writeln!(classes, "cdef tuple LEAVES = ({})\n", tuple_body(&leaves));

    // Actions
    let mut funcs = String::new();
    let (mut kinds, mut args, mut args2, mut settle) = (vec![], vec![], vec![], vec![]);
    let mut code: Vec<String> = Vec::new();
    let mut at = 0;
    let mut stack = 1;
    let mut acts = Vec::new();
    // Productions with the same action share it
    let mut done: HashMap<FunId, (&str, i64, i64)> = HashMap::new();
    let tokens: Vec<bool> = c.tokens.iter().map(|t| x.open[all.of(&t.ty).index()]).collect();
    for (p, pr) in g.prods.iter().enumerate() {
        let is_open = |s: &GSym| match s {
            GSym::T(t) => *t >= FIRST_TOKEN && tokens[*t - FIRST_TOKEN],
            GSym::N(n) => x.open[x.p.nonterms[*n].index()],
        };
        let mut closed = !is_open(&GSym::N(pr.lhs)) && !pr.rhs.iter().any(is_open);
        let pick = |i: usize| if i == 0 && pr.rhs.len() == 1 { ("TY_UNIT", 0, 0) } else { ("TY_PICK", i as i64, 0) };
        let (kind, arg, arg2) = match &x.p.code.actions[p] {
            ProdAction::Accept | ProdAction::BuilderNil => ("TY_NONE", 0, 0),
            ProdAction::Pick(j) => pick(*j),
            ProdAction::Freeze => ("TY_FREEZE", 0, 0),
            ProdAction::BuilderOne => ("TY_CONS", 0, -1),
            ProdAction::BuilderPush { list, elem } => ("TY_CONS", *elem as i64, *list as i64),
            ProdAction::Run(id) => {
                let f = x.p.code.fun(*id);
                closed = closed && !f.flags.externs.iter().any(|e| x.open[x.p.code.externs[*e].ret.index()]);
                closed = closed && !f.flags.reads.iter().chain(&f.flags.writes).any(|h| x.open[x.p.code.handlers[*h].state.index()]);
                match simple(x, f) {
                    Some(Simple::None) => ("TY_NONE", 0, 0),
                    Some(Simple::Empty) => ("TY_EMPTY", 0, 0),
                    Some(Simple::Pick(j)) => pick(j),
                    None => *done.entry(*id).or_insert_with(|| {
                        if let Some((ops, max)) = Coder::action(x, &cy, f) {
                            stack = stack.max(max);
                            let start = at;
                            at += ops.matches(',').count() + 1;
                            code.push(ops);
                            ("TY_CODE", start as i64, 0)
                        } else {
                            cython_action(x, &cy, p, f, &mut funcs);
                            acts.push(p);
                            ("TY_FUNC", acts.len() as i64 - 1, 0)
                        }
                    }),
                }
            }
        };
        kinds.push(kind.to_string());
        args.push(arg.to_string());
        args2.push(arg2.to_string());
        settle.push((closed as u8).to_string());
    }

    // Functions
    let user = |f: &(usize, &Fun)| is_function(f.1);
    for (i, _) in x.p.code.funs.iter().enumerate().filter(user) {
        cython_function(x, &cy, FunId(i as u32), &mut funcs);
    }
    if c.has_effects() {
        cython_guards(x, &cy, &mut funcs);
    }
    for &i in cy.located.borrow().iter() {
        let s = shape(x, FunId(i as u32));
        let n = x.p.code.funs[i].params.len() + s.loc as usize + s.reports as usize;
        let declared: String = (0..n).map(|k| format!(", object x{}", k)).collect();
        let passed: String = (0..n).map(|k| format!(", x{}", k)).collect();
        let _ = write!(
            funcs,
            "\ncdef object located_{0}(ty_act* a, object at_{1}):\n    try:\n        return fn_{0}(a{2})\n    except ActionError as e:\n        raise host_error(e, at_) from None\n\n",
            i, declared, passed
        );
    }
    let mut makers = String::new();
    for &k in cy.arities.borrow().iter() {
        let ps: Vec<String> = (0..k).map(|i| format!(", object x{}", i)).collect();
        let _ = write!(makers, "\ncdef object node{}(ty_act* a, int c{}):\n    cdef PyObject* f[{}]\n", k, ps.concat(), k.max(1));
        for i in 0..k {
            let _ = write!(makers, "    f[{0}] = <PyObject*>x{0}\n    Py_INCREF(x{0})\n", i);
        }
        makers.push_str("    return ty_node(c, f, a.settle)\n\n");
    }
    let mut funcs = makers + &funcs;
    let _ = write!(funcs, "\nctypedef object (*action_fn)(ty_act*)\ncdef action_fn FUNCS[{}]\n", acts.len().max(1));
    for (i, p) in acts.iter().enumerate() {
        let _ = writeln!(funcs, "FUNCS[{}] = act_{}", i, p);
    }
    let checks: BTreeSet<usize> = x.p.code.checks.iter().flatten().map(|f| f.index()).collect();
    let _ = write!(
        funcs,
        "\n# The functions of `#[check]`\ncdef dict CHECKS = {{{}}}\n\n\ncdef object run_check(int i, ty_act* a, object loc, object reporter, object value):\n",
        checks.iter().map(|&i| format!("{}: {}", py_str(&x.p.names.funs[i]), i)).collect::<Vec<_>>().join(", ")
    );
    for &i in &checks {
        let _ = write!(funcs, "    if i == {}:\n        return fn_{}(a, loc, reporter, value)\n", i, i);
    }
    funcs.push_str("    raise Unreachable()\n\n");

    let consts = cy.consts.borrow();
    let mut tables = format!(
        "    enum {{ TY_NPRODS = {}, TY_NCLASSES = {}, TY_NTYPES = {}, TY_MAX_RHS = {}, TY_STACK = {} }};\n",
        g.prods.len(),
        cy.classes.len(),
        cy.classes.len() + bases.len(),
        g.prods.iter().map(|p| p.rhs.len()).max().unwrap_or(0),
        stack
    );
    tables.push_str(&table("ty_class", "ty_classes", &infos));
    tables.push_str(&format!("    static PyObject *ty_consts[{}];\n", consts.len().max(1)));
    let ints = |f: &dyn Fn(&crate::grammar::Production) -> usize| -> Vec<String> { g.prods.iter().map(|p| f(p).to_string()).collect() };
    tables.push_str("    /* The productions: left-hand side, length, how the action runs, its arguments, and whether what it\n       makes can be settled */\n");
    tables.push_str(&table("const int", "ty_prod_lhs", &ints(&|p| p.lhs)));
    tables.push_str(&table("const int", "ty_prod_len", &ints(&|p| p.rhs.len())));
    tables.push_str(&table("const int", "ty_prod_kind", &kinds));
    tables.push_str(&table("const int", "ty_prod_arg", &args));
    tables.push_str(&table("const int", "ty_prod_arg2", &args2));
    tables.push_str(&table("const int", "ty_prod_settle", &settle));
    let (pool, nesting) = x.p.nesting_pool();
    tables.push_str("    /* For the limit of the depth of the values, where the entry of a production is, plus 1, and the\n       entries. An entry is 1 if the production adds a level, or 0, then how many symbols follow, of whose values\n       it is the largest depth. Without one (0) it is that of the symbol if there is only one, else 0 */\n");
    tables.push_str(&table("const int", "ty_prod_nesting", &nesting.iter().map(|k| k.map_or(0, |k| k + 1).to_string()).collect::<Vec<_>>()));
    tables.push_str(&table("const int", "ty_nesting", &pool.iter().map(|x| x.to_string()).collect::<Vec<_>>()));
    tables.push_str("    /* The actions that ty_run runs */\n    static const int ty_code[] = {\n");
    for x in &code {
        let _ = writeln!(tables, "        {},", x);
    }
    tables.push_str("        TY_RETURN,0\n    };\n");

    let src = crate::backend::runtime_for(TEMPLATE, c, false)
        .replace("@HEADER@", &crate::emit::line_header(&c.name, "# "))
        .replace("@MODULE@", &snake_case(&c.name))
        .replace("@EXTENSION@", &extension(c))
        .replace("@TABLES@\n", &tables)
        .replace("@CLASSES@\n", &classes)
        .replace("@CONSTS@", &tuple_body(&consts))
        .replace("@FUNCS@\n", &funcs);
    // FNV-1a of the runtime and of this source
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in crate::backend::runtime_for(RUNTIME, c, false).bytes().chain(src.bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    let abi = format!("{:016x}", h);
    (src.replace("@ABI@", &abi), abi)
}
