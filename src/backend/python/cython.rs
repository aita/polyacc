//! The Cython half of the Python output (`polyacc build --target python --cython`): the source of an
//! extension module with a typed class for each class of the grammar, and the lexer, the parsing loop,
//! the actions and the functions in C. The template is speedups.pyx; this fills in what depends on the
//! grammar.
//!
//! An action that only builds values (`{ Binop { op: o, lhs: a, rhs: b } }`), as most do, becomes data
//! for the stack machine `ty_run` of the template; the others and the `fn`s become Cython functions,
//! which `FnGen` generates as it does the Python ones.

use super::*;
use std::cell::RefCell;
use std::collections::BTreeSet;

const TEMPLATE: &str = include_str!("speedups.pyx");

/// The name of the extension module
pub fn extension(c: &Checked) -> String {
    format!("_polyacc_{}", snake_case(&c.name))
}

/// What the generated code refers to: the classes `T<i>` and the constants
pub struct Cython<'a> {
    c: &'a Checked,
    /// The constructors and records with a class, and their indexes
    classes: Vec<(TypeId, usize)>,
    index: HashMap<(TypeId, usize), usize>,
    /// Python expressions over `ns`, the globals of the module
    consts: RefCell<Vec<String>>,
    const_index: RefCell<HashMap<String, usize>>,
    /// The numbers of fields for which `node<n>` is called
    arities: RefCell<BTreeSet<usize>>,
}

impl<'a> Cython<'a> {
    fn new(c: &'a Checked) -> Self {
        let mut classes = Vec::new();
        for (i, d) in c.types.decls.iter().enumerate() {
            let id = TypeId(i as u32);
            match &d.kind {
                _ if id == c.syntax_error_type || d.is_enum() => {}
                TypeKind::Variant(cs) => classes.extend((0..cs.len()).map(|k| (id, k))),
                TypeKind::Record(_) => classes.push((id, 0)),
                TypeKind::Pending => {}
            }
        }
        let index = classes.iter().enumerate().map(|(i, &k)| (k, i)).collect();
        Cython { c, classes, index, consts: Default::default(), const_index: Default::default(), arities: Default::default() }
    }

    pub fn class(&self, key: (TypeId, usize)) -> String {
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
    pub fn node(&self, key: (TypeId, usize), fields: &[String]) -> String {
        self.arities.borrow_mut().insert(fields.len());
        format!("node{}(a, {}{})", fields.len(), self.index[&key], fields.iter().map(|f| format!(", {}", f)).collect::<String>())
    }

    /// Field names of a class, and whether the last is the automatic location
    fn fields(&self, (id, k): (TypeId, usize)) -> (Vec<String>, bool) {
        if matches!(self.c.types.get(id).kind, TypeKind::Record(_)) {
            return (Names::record_fields(self.c, id), false);
        }
        let mut fields = Names::ctor_fields(self.c, id, k);
        let auto = Names::auto_loc(self.c, id, k);
        let has = auto.is_some();
        fields.extend(auto);
        (fields, has)
    }
}

/// Where the value and the location of a slot of an action are: on the parser's stack, or, for an
/// inlined rule, on the stack of `ty_run`
#[derive(Clone, Copy)]
enum Place {
    Rhs(usize),
    Stack { value: usize, loc: usize },
}

/// The code of an action for `ty_run`
struct Coder<'a> {
    cy: &'a Cython<'a>,
    names: &'a Names,
    code: String,
    depth: usize,
    max: usize,
}

impl Coder<'_> {
    /// An operation that takes `pop` values from the stack and pushes one
    fn op(&mut self, op: &str, arg: usize, pop: usize) {
        let _ = write!(self.code, "{},{}, ", op, arg);
        self.depth = self.depth + 1 - pop;
        self.max = self.max.max(self.depth);
    }

    /// The value of an action is left on the stack, above those of the inlined rules. outer: where on the
    /// stack its location is, unless it is the location of the reduction. None if `ty_run` cannot do it
    fn action(&mut self, ua: &UserAction, outer: Option<usize>) -> Option<()> {
        let alt = &self.cy.c.rules[ua.rule].alts[ua.alt];
        let mut slots = Vec::new();
        for s in &ua.slots {
            slots.push(match s {
                SlotSrc::Rhs(j) => Place::Rhs(*j),
                SlotSrc::Inline(inner) => {
                    let _ = write!(self.code, "TY_RANGE,{}, {},{}, ", inner.range.0, inner.range.1, outer.map_or(-1, |o| o as i64));
                    let loc = self.depth;
                    self.depth += 1;
                    self.max = self.max.max(self.depth);
                    self.action(inner, Some(loc))?;
                    Place::Stack { value: self.depth - 1, loc }
                }
            });
        }
        self.expr(&alt.action, &slots, outer)
    }

    fn exprs(&mut self, es: &[TExpr], slots: &[Place], outer: Option<usize>) -> Option<usize> {
        for e in es {
            self.expr(e, slots, outer)?;
        }
        Some(es.len())
    }

    fn loc(&mut self, outer: Option<usize>) {
        match outer {
            None => self.op("TY_LOC", 0, 0),
            Some(i) => self.op("TY_LOAD", i, 0),
        }
    }

    fn expr(&mut self, e: &TExpr, slots: &[Place], outer: Option<usize>) -> Option<()> {
        let c = self.cy.c;
        let constant = |s: &mut Self, x: String| {
            let k = s.cy.constant(x);
            s.op("TY_CONST", k, 0);
        };
        match &e.kind {
            TExprKind::Var(VarRef::Slot(i)) => match slots[*i] {
                Place::Rhs(j) => self.op("TY_SLOT", j, 0),
                Place::Stack { value, .. } => self.op("TY_LOAD", value, 0),
            },
            TExprKind::Int(n) => constant(self, n.to_string()),
            TExprKind::Float(f) => constant(self, py_float(*f)),
            TExprKind::Str(s) => constant(self, py_str(s)),
            TExprKind::Bool(b) => constant(self, if *b { "True" } else { "False" }.into()),
            TExprKind::Unit => constant(self, "()".into()),
            TExprKind::None => constant(self, "None".into()),
            TExprKind::Some(x) => self.expr(x, slots, outer)?,
            TExprKind::Ctor { ty, ctor, .. } if c.types.get(*ty).is_enum() => {
                constant(self, format!("ns[{}].{}", py_str(&self.names.ty[ty.0 as usize]), c.types.ctor(*ty, *ctor).name))
            }
            TExprKind::Ctor { ty, ctor, args } => {
                let mut n = self.exprs(args, slots, outer)?;
                if Names::auto_loc(c, *ty, *ctor).is_some() {
                    self.loc(outer);
                    n += 1;
                }
                self.op("TY_NODE", self.cy.index[&(*ty, *ctor)], n);
            }
            TExprKind::Record { ty, fields } if *ty != c.syntax_error_type => {
                let n = self.exprs(fields, slots, outer)?;
                self.op("TY_NODE", self.cy.index[&(*ty, 0)], n);
            }
            TExprKind::Tuple(es) => {
                let n = self.exprs(es, slots, outer)?;
                self.op("TY_TUPLE", n, n);
            }
            TExprKind::List(es) => {
                let n = self.exprs(es, slots, outer)?;
                self.op("TY_LIST", n, n);
            }
            TExprKind::Cons(h, t) => {
                self.expr(h, slots, outer)?;
                self.expr(t, slots, outer)?;
                self.op("TY_PREPEND", 0, 2);
            }
            TExprKind::Append(a, b) => {
                self.expr(a, slots, outer)?;
                self.expr(b, slots, outer)?;
                self.op("TY_APPEND", 0, 2);
            }
            TExprKind::Call(Callee::Builtin(Builtin::ListRev), es) => {
                self.expr(&es[0], slots, outer)?;
                self.op("TY_REVERSE", 0, 1);
            }
            TExprKind::Loc(None) => self.loc(outer),
            TExprKind::Loc(Some(i)) => match slots[*i] {
                Place::Rhs(j) => self.op("TY_SYM_LOC", j, 0),
                Place::Stack { loc, .. } => self.op("TY_LOAD", loc, 0),
            },
            _ => return None,
        }
        Some(())
    }
}

/// Which functions call an extern that returns a container, themselves or through other functions
fn calling(c: &Checked, open: &OpenTypes) -> Vec<bool> {
    let mut out = vec![false; c.funs.len()];
    loop {
        let next: Vec<bool> = c.funs.iter().map(|f| calls(&f.body, open, &out)).collect();
        if next == out {
            return out;
        }
        out = next;
    }
}

/// Whether an expression calls an extern that returns a container. funs: the functions that do
fn calls(e: &TExpr, open: &OpenTypes, funs: &[bool]) -> bool {
    let here = match &e.kind {
        TExprKind::Call(Callee::Extern(i), _) => open.is_open(&open.c.externs[*i].ret),
        TExprKind::Call(Callee::Fun(i), _) => funs[*i],
        _ => false,
    };
    here || e.children().into_iter().any(|x| calls(x, open, funs))
}

fn action_calls(ua: &UserAction, open: &OpenTypes, funs: &[bool]) -> bool {
    calls(&open.c.rules[ua.rule].alts[ua.alt].action, open, funs)
        || ua.slots.iter().any(|s| matches!(s, SlotSrc::Inline(u) if action_calls(u, open, funs)))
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
pub fn generate(x: &Cx, g: &Grammar, n: &Names) -> (String, String) {
    let c = x.p.c;
    let cy = Cython::new(c);
    let open = OpenTypes::new(c);
    let calling = calling(c, &open);

    // Classes: the base class of each variant type, then a class for each constructor and record
    let bases: Vec<TypeId> = (0..c.types.decls.len())
        .map(|i| TypeId(i as u32))
        .filter(|&id| id != c.syntax_error_type && matches!(&c.types.get(id).kind, TypeKind::Variant(_)) && !c.types.get(id).is_enum())
        .collect();
    let mut classes = String::new();
    for (i, id) in bases.iter().enumerate() {
        let _ = write!(classes, "cdef class T{}(Node):  # {}\n    pass\n\n\n", cy.classes.len() + i, n.ty[id.0 as usize]);
    }
    let mut listed = Vec::new();
    let mut infos = Vec::new();
    for (i, &(id, k)) in cy.classes.iter().enumerate() {
        let (fields, auto) = cy.fields((id, k));
        let (name, base) = match bases.iter().position(|b| *b == id) {
            Some(b) => (&n.ctor[&(id, k)], format!("T{}", cy.classes.len() + b)),
            None => (&n.ty[id.0 as usize], "Node".to_string()),
        };
        let slots: Vec<String> = (0..fields.len()).map(|j| format!("f{}", j)).collect();
        let body = if slots.is_empty() { "pass".to_string() } else { format!("cdef object {}", slots.join(", ")) };
        let _ = write!(classes, "@cython.trashcan(True)\ncdef class T{}({}):  # {}({})\n    {}\n\n\n", i, base, name, fields.join(", "), body);
        listed.push(format!("({}, T{})", py_str(name), i));
        infos.push(format!("{{0, {}, {}, {}}}", fields.len(), fields.len() - auto as usize, !open.is_open(&Ty::Named(id)) as u8));
    }
    for (i, id) in bases.iter().enumerate() {
        listed.push(format!("({}, T{})", py_str(&n.ty[id.0 as usize]), cy.classes.len() + i));
    }
    let leaves: Vec<String> = (0..c.types.decls.len()).filter(|&i| c.types.decls[i].is_enum()).map(|i| py_str(&n.ty[i])).collect();
    let _ = write!(classes, "# The classes of the module they stand for, and its enums\ncdef tuple CLASSES = ({})\n", tuple_body(&listed));
    let _ = writeln!(classes, "cdef tuple LEAVES = ({})\n", tuple_body(&leaves));

    // Actions
    let mut funcs = String::new();
    let (mut kinds, mut args, mut args2, mut settle) = (vec![], vec![], vec![], vec![]);
    let mut code: Vec<String> = Vec::new();
    let mut at = 0;
    let mut stack = 1;
    let mut acts = Vec::new();
    for (p, pr) in g.prods.iter().enumerate() {
        let ty_of = |s: &crate::grammar::GSym| match s {
            crate::grammar::GSym::T(t) if *t >= FIRST_TOKEN => c.tokens[*t - FIRST_TOKEN].ty.clone(),
            crate::grammar::GSym::T(_) => Ty::Unit,
            crate::grammar::GSym::N(x) => g.nonterms[*x].ty.clone(),
        };
        let mut closed = !open.is_open(&g.nonterms[pr.lhs].ty) && !pr.rhs.iter().any(|s| open.is_open(&ty_of(s)));
        let pick = |i: usize| if i == 0 && pr.rhs.len() == 1 { ("TY_UNIT", 0, 0) } else { ("TY_PICK", i as i64, 0) };
        let (kind, arg, arg2) = match &pr.action {
            ProdAction::Accept | ProdAction::OptNone | ProdAction::BuilderNil => ("TY_NONE", 0, 0),
            ProdAction::OptSome | ProdAction::Identity => pick(0),
            ProdAction::ListEmpty => ("TY_EMPTY", 0, 0),
            ProdAction::ListFreeze => ("TY_FREEZE", 0, 0),
            ProdAction::BuilderSingle => ("TY_CONS", 0, -1),
            ProdAction::BuilderCons { list, elem } => ("TY_CONS", *elem as i64, *list as i64),
            ProdAction::User(ua) => {
                closed = closed && !action_calls(ua, &open, &calling);
                let alt = &c.rules[ua.rule].alts[ua.alt];
                let direct = ua.slots.iter().all(|s| matches!(s, SlotSrc::Rhs(_)));
                let mut coder = Coder { cy: &cy, names: n, code: String::new(), depth: 0, max: 0 };
                match &alt.action.kind {
                    TExprKind::Var(VarRef::Slot(i)) if direct => {
                        let SlotSrc::Rhs(j) = ua.slots[*i] else { unreachable!() };
                        pick(j)
                    }
                    TExprKind::List(es) if es.is_empty() && direct => ("TY_EMPTY", 0, 0),
                    _ if coder.action(ua, None).is_some() => {
                        stack = stack.max(coder.max);
                        coder.code.push_str("TY_RETURN,0");
                        let start = at;
                        at += coder.code.matches(',').count() + 1;
                        code.push(coder.code);
                        ("TY_CODE", start as i64, 0)
                    }
                    _ => {
                        let mut f = FnGen::new(c, n);
                        f.cy = Some(&cy);
                        let r = f.user_action(ua, "LOC(a)".into());
                        f.drop_dead_locs(&r);
                        let _ = write!(funcs, "\ncdef object act_{}(ty_act* a):\n    # {}\n", p, g.show_prod(p, None));
                        for l in &f.lines {
                            let _ = writeln!(funcs, "{}", l);
                        }
                        let _ = write!(funcs, "    return {}\n\n", r);
                        acts.push(p);
                        ("TY_FUNC", acts.len() as i64 - 1, 0)
                    }
                }
            }
        };
        kinds.push(kind.to_string());
        args.push(arg.to_string());
        args2.push(arg2.to_string());
        settle.push((closed as u8).to_string());
    }

    // Functions
    for (i, fd) in c.funs.iter().enumerate() {
        let mut f = FnGen::new(c, n);
        f.cy = Some(&cy);
        f.in_fun = true;
        let rep = if fd.reports { ", object reporter" } else { "" };
        let mut params = Vec::new();
        for (p, _) in &fd.params {
            let v = f.fresh(p);
            f.params.push(v.clone());
            f.scope.push((p.clone(), v.clone()));
            params.push(v);
        }
        let cx = Ctx { slots: vec![], slot_locs: vec![], loc: "loc".into() };
        let shape = body::shape(x, crate::ir::code::FunId(i as u32));
        f.fun_body(fd, &cx);
        let _ = write!(
            funcs,
            "\ncdef inline object fn_{}(ty_act* a, object loc{}{}):  # {}\n    if a.depth >= FN_DEPTH:\n        return deep({}, ({}{}{}))\n    a.depth += 1\n",
            i,
            rep,
            params.iter().map(|p| format!(", object {}", p)).collect::<String>(),
            fd.name,
            py_str(&n.fun[i]),
            ["<object>a.externs, ", "loc, ", "reporter, "].iter().zip([shape.externs, shape.loc, shape.reports]).filter(|x| x.1).map(|x| *x.0).collect::<String>(),
            params.iter().map(|p| format!("{}, ", p)).collect::<String>(),
            "",
        );
        for l in &f.lines {
            let _ = writeln!(funcs, "{}", l);
        }
        funcs.push('\n');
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
    let checks: BTreeSet<usize> = c.rules.iter().filter_map(|r| r.check).collect();
    let _ = write!(
        funcs,
        "\n# The functions of `#[check]`\ncdef dict CHECKS = {{{}}}\n\n\ncdef object run_check(int i, ty_act* a, object loc, object reporter, object value):\n",
        checks.iter().map(|&i| format!("{}: {}", py_str(&n.fun[i]), i)).collect::<Vec<_>>().join(", ")
    );
    for &i in &checks {
        let _ = write!(funcs, "    if i == {}:\n        return fn_{}(a, loc{}, value)\n", i, i, if c.funs[i].reports { ", reporter" } else { "" });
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
    tables.push_str("    /* The actions that ty_run runs */\n    static const int ty_code[] = {\n");
    for x in &code {
        let _ = writeln!(tables, "        {},", x);
    }
    tables.push_str("        TY_RETURN,0\n    };\n");

    let src = TEMPLATE
        .replace("@HEADER@", &crate::emit::line_header(&c.name, "# "))
        .replace("@MODULE@", &snake_case(&c.name))
        .replace("@EXTENSION@", &extension(c))
        .replace("@TABLES@\n", &tables)
        .replace("@CLASSES@\n", &classes)
        .replace("@CONSTS@", &tuple_body(&consts))
        .replace("@FUNCS@\n", &funcs);
    // FNV-1a of the runtime and of this source
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in RUNTIME.bytes().chain(src.bytes()) {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    let abi = format!("{:016x}", h);
    (src.replace("@ABI@", &abi), abi)
}
