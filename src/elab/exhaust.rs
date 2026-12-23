//! Exhaustiveness and redundancy checking for `case` (Maranget's usefulness algorithm).

use super::texpr::TPat;
use super::types::{Payload, Ty, TypeKind, TypeTable};

#[derive(Clone, Debug, PartialEq)]
enum Con {
    Variant(usize),
    Bool(bool),
    Unit,
    Tuple(usize),
    Record,
    Nil,
    Cons,
    None,
    Some,
    Int(i64),
    Str(String),
}

pub struct Analysis {
    /// Example of an unmatched value
    pub missing: Option<String>,
    /// Indices of unreachable arms
    pub redundant: Vec<usize>,
}

/// `guarded[i]`: arm `i` has an `if` guard. Such an arm may not match even when its pattern does, so
/// it neither counts toward exhaustiveness nor makes a later arm unreachable (it can itself be
/// unreachable, though).
pub fn analyze(types: &TypeTable, ty: &Ty, arms: &[TPat], guarded: &[bool]) -> Analysis {
    let cx = Cx { types };
    let mut rows: Vec<Vec<TPat>> = Vec::new();
    let mut redundant = Vec::new();
    for (i, p) in arms.iter().enumerate() {
        if !cx.useful(&rows, std::slice::from_ref(p), std::slice::from_ref(ty)) {
            redundant.push(i);
        }
        if !guarded.get(i).copied().unwrap_or(false) {
            rows.push(vec![p.clone()]);
        }
    }
    let missing = cx.witness(&rows, std::slice::from_ref(ty)).map(|w| cx.show(&w[0], ty));
    Analysis { missing, redundant }
}

/// Whether the pattern has the type, all the way down
pub fn fits(types: &TypeTable, ty: &Ty, p: &TPat) -> bool {
    let all = |tys: &[Ty], ps: &[TPat]| tys.len() == ps.len() && tys.iter().zip(ps).all(|(t, p)| fits(types, t, p));
    match (p, ty) {
        (TPat::Wild | TPat::Var(_), _) => true,
        (TPat::As(_, p), _) => fits(types, ty, p),
        (TPat::Int(_), Ty::Int) | (TPat::Str(_), Ty::String) | (TPat::Bool(_), Ty::Bool) | (TPat::Unit, Ty::Unit) => true,
        (TPat::Tuple(ps), Ty::Tuple(ts)) => all(ts, ps),
        (TPat::Ctor { ty: id, ctor, args }, Ty::Named(n)) => id == n && all(&types.ctor(*id, *ctor).payload.tys(), args),
        (TPat::Record { ty: id, fields }, Ty::Named(n)) => {
            id == n && all(&types.record_fields(*id).unwrap().iter().map(|f| f.ty.clone()).collect::<Vec<_>>(), fields)
        }
        (TPat::Nil, Ty::List(_)) | (TPat::None, Ty::Option(_)) => true,
        (TPat::Cons(h, t), Ty::List(a)) => fits(types, a, h) && fits(types, ty, t),
        (TPat::Some(p), Ty::Option(a)) => fits(types, a, p),
        _ => false,
    }
}

struct Cx<'a> {
    types: &'a TypeTable,
}

fn head(p: &TPat) -> Option<(Con, Vec<TPat>)> {
    Some(match p {
        TPat::Wild | TPat::Var(_) => return None,
        TPat::As(_, p) => return head(p),
        TPat::Int(n) => (Con::Int(*n), vec![]),
        TPat::Str(s) => (Con::Str(s.clone()), vec![]),
        TPat::Bool(b) => (Con::Bool(*b), vec![]),
        TPat::Unit => (Con::Unit, vec![]),
        TPat::Tuple(ps) => (Con::Tuple(ps.len()), ps.clone()),
        TPat::Ctor { ctor, args, .. } => (Con::Variant(*ctor), args.clone()),
        TPat::Record { fields, .. } => (Con::Record, fields.clone()),
        TPat::Nil => (Con::Nil, vec![]),
        TPat::Cons(h, t) => (Con::Cons, vec![(**h).clone(), (**t).clone()]),
        TPat::None => (Con::None, vec![]),
        TPat::Some(p) => (Con::Some, vec![(**p).clone()]),
    })
}

impl<'a> Cx<'a> {
    /// All constructors of the type (when finite).
    fn all_cons(&self, ty: &Ty) -> Option<Vec<Con>> {
        Some(match ty {
            Ty::Bool => vec![Con::Bool(false), Con::Bool(true)],
            Ty::Unit => vec![Con::Unit],
            Ty::Tuple(ts) => vec![Con::Tuple(ts.len())],
            Ty::List(_) => vec![Con::Nil, Con::Cons],
            Ty::Option(_) => vec![Con::None, Con::Some],
            Ty::Named(id) => match &self.types.get(*id).kind {
                TypeKind::Variant(cs) => (0..cs.len()).map(Con::Variant).collect(),
                TypeKind::Record(_) => vec![Con::Record],
                TypeKind::Pending => return None,
            },
            _ => return None,
        })
    }

    fn sub_tys(&self, ty: &Ty, c: &Con) -> Vec<Ty> {
        match (ty, c) {
            (Ty::Tuple(ts), _) => ts.clone(),
            (Ty::List(a), Con::Cons) => vec![(**a).clone(), ty.clone()],
            (Ty::Option(a), Con::Some) => vec![(**a).clone()],
            (Ty::Named(id), Con::Variant(i)) => self.types.ctor(*id, *i).payload.tys(),
            (Ty::Named(id), Con::Record) => self.types.record_fields(*id).unwrap().iter().map(|f| f.ty.clone()).collect(),
            _ => vec![],
        }
    }

    fn specialize(&self, rows: &[Vec<TPat>], c: &Con, arity: usize) -> Vec<Vec<TPat>> {
        rows.iter()
            .filter_map(|row| match head(&row[0]) {
                None => {
                    let mut r = vec![TPat::Wild; arity];
                    r.extend_from_slice(&row[1..]);
                    Some(r)
                }
                Some((hc, args)) if hc == *c => {
                    let mut r = args;
                    r.extend_from_slice(&row[1..]);
                    Some(r)
                }
                _ => None,
            })
            .collect()
    }

    fn default_rows(&self, rows: &[Vec<TPat>]) -> Vec<Vec<TPat>> {
        rows.iter().filter(|r| head(&r[0]).is_none()).map(|r| r[1..].to_vec()).collect()
    }

    fn heads(&self, rows: &[Vec<TPat>]) -> Vec<Con> {
        let mut v: Vec<Con> = Vec::new();
        for r in rows {
            if let Some((c, _)) = head(&r[0]) {
                if !v.contains(&c) {
                    v.push(c);
                }
            }
        }
        v
    }

    /// Whether `q` matches some value that none of `rows` matches.
    fn useful(&self, rows: &[Vec<TPat>], q: &[TPat], tys: &[Ty]) -> bool {
        if q.is_empty() {
            return rows.is_empty();
        }
        let ty = &tys[0];
        match head(&q[0]) {
            Some((c, args)) => {
                let sub = self.sub_tys(ty, &c);
                let arity = args.len();
                let mut nq = args;
                nq.extend_from_slice(&q[1..]);
                let mut nt = sub;
                nt.extend_from_slice(&tys[1..]);
                self.useful(&self.specialize(rows, &c, arity), &nq, &nt)
            }
            None => {
                let heads = self.heads(rows);
                match self.all_cons(ty) {
                    Some(all) if !heads.is_empty() && all.iter().all(|c| heads.contains(c)) => all.iter().any(|c| {
                        let sub = self.sub_tys(ty, c);
                        let mut nq = vec![TPat::Wild; sub.len()];
                        nq.extend_from_slice(&q[1..]);
                        let mut nt = sub.clone();
                        nt.extend_from_slice(&tys[1..]);
                        self.useful(&self.specialize(rows, c, sub.len()), &nq, &nt)
                    }),
                    _ => self.useful(&self.default_rows(rows), &q[1..], &tys[1..]),
                }
            }
        }
    }

    /// Example of a value that no row matches.
    fn witness(&self, rows: &[Vec<TPat>], tys: &[Ty]) -> Option<Vec<TPat>> {
        if tys.is_empty() {
            return if rows.is_empty() { Some(vec![]) } else { None };
        }
        let ty = &tys[0];
        let heads = self.heads(rows);
        let all = self.all_cons(ty);
        let complete = matches!(&all, Some(a) if !heads.is_empty() && a.iter().all(|c| heads.contains(c)));
        if complete {
            for c in all.unwrap() {
                let sub = self.sub_tys(ty, &c);
                let mut nt = sub.clone();
                nt.extend_from_slice(&tys[1..]);
                if let Some(w) = self.witness(&self.specialize(rows, &c, sub.len()), &nt) {
                    let (args, rest) = w.split_at(sub.len());
                    let mut out = vec![self.build(ty, &c, args.to_vec())];
                    out.extend_from_slice(rest);
                    return Some(out);
                }
            }
            None
        } else {
            let w = self.witness(&self.default_rows(rows), &tys[1..])?;
            let head = match &all {
                Some(a) if !heads.is_empty() => {
                    let c = a.iter().find(|c| !heads.contains(c)).unwrap().clone();
                    let n = self.sub_tys(ty, &c).len();
                    self.build(ty, &c, vec![TPat::Wild; n])
                }
                _ => TPat::Wild,
            };
            let mut out = vec![head];
            out.extend(w);
            Some(out)
        }
    }

    fn build(&self, ty: &Ty, c: &Con, args: Vec<TPat>) -> TPat {
        let mut it = args.into_iter();
        match c {
            Con::Variant(i) => {
                let Ty::Named(id) = ty else { unreachable!() };
                TPat::Ctor { ty: *id, ctor: *i, args: it.collect() }
            }
            Con::Record => {
                let Ty::Named(id) = ty else { unreachable!() };
                TPat::Record { ty: *id, fields: it.collect() }
            }
            Con::Bool(b) => TPat::Bool(*b),
            Con::Unit => TPat::Unit,
            Con::Tuple(_) => TPat::Tuple(it.collect()),
            Con::Nil => TPat::Nil,
            Con::Cons => {
                let h = it.next().unwrap();
                let t = it.next().unwrap();
                TPat::Cons(Box::new(h), Box::new(t))
            }
            Con::None => TPat::None,
            Con::Some => TPat::Some(Box::new(it.next().unwrap())),
            Con::Int(n) => TPat::Int(*n),
            Con::Str(s) => TPat::Str(s.clone()),
        }
    }

    /// Display a witness in the spec's pattern syntax.
    fn show(&self, p: &TPat, ty: &Ty) -> String {
        match p {
            TPat::Wild | TPat::Var(_) => "_".into(),
            TPat::As(_, p) => self.show(p, ty),
            TPat::Int(n) => n.to_string(),
            TPat::Str(s) => format!("{:?}", s),
            TPat::Bool(b) => b.to_string(),
            TPat::Unit => "()".into(),
            TPat::Tuple(ps) => {
                let tys = self.sub_tys(ty, &Con::Tuple(ps.len()));
                format!("({})", ps.iter().zip(&tys).map(|(p, t)| self.show(p, t)).collect::<Vec<_>>().join(", "))
            }
            TPat::Nil | TPat::Cons(..) => {
                // `[a, b]`, or `[a, b, ..rest]` when the tail is not a fixed-length list
                let mut items = Vec::new();
                let mut cur = p;
                let mut cur_ty = ty.clone();
                loop {
                    match cur {
                        TPat::Cons(h, t) => {
                            let tys = self.sub_tys(&cur_ty, &Con::Cons);
                            items.push(self.show(h, &tys[0]));
                            cur = t;
                            cur_ty = tys[1].clone();
                        }
                        TPat::Nil => break,
                        other => {
                            let rest = self.show(other, &cur_ty);
                            items.push(if rest == "_" { "..".into() } else { format!("..{}", rest) });
                            break;
                        }
                    }
                }
                format!("[{}]", items.join(", "))
            }
            TPat::None => "None".into(),
            TPat::Some(p) => {
                let tys = self.sub_tys(ty, &Con::Some);
                format!("Some({})", self.show(p, &tys[0]))
            }
            TPat::Ctor { ty: id, ctor, args } => {
                let c = self.types.ctor(*id, *ctor);
                let tys = c.payload.tys();
                match &c.payload {
                    Payload::None => c.name.clone(),
                    Payload::Tuple(_) if args.iter().all(|a| matches!(a, TPat::Wild)) => format!("{}(..)", c.name),
                    Payload::Tuple(_) => {
                        let parts: Vec<String> = args.iter().zip(&tys).map(|(p, t)| self.show(p, t)).collect();
                        format!("{}({})", c.name, parts.join(", "))
                    }
                    Payload::Record(fs) => format!("{} {}", c.name, self.show_fields(fs.iter().map(|f| f.name.as_str()), args, &tys)),
                }
            }
            TPat::Record { ty: id, fields } => {
                let d = self.types.get(*id);
                let fs = self.types.record_fields(*id).unwrap();
                let tys: Vec<Ty> = fs.iter().map(|f| f.ty.clone()).collect();
                format!("{} {}", d.ctor, self.show_fields(fs.iter().map(|f| f.name.as_str()), fields, &tys))
            }
        }
    }

    fn show_fields<'b>(&self, names: impl Iterator<Item = &'b str>, args: &[TPat], tys: &[Ty]) -> String {
        let parts: Vec<String> = names
            .zip(args)
            .zip(tys)
            .filter(|((_, p), _)| !matches!(p, TPat::Wild))
            .map(|((n, p), t)| format!("{}: {}", n, self.show(p, t)))
            .collect();
        if parts.len() == args.len() {
            format!("{{ {} }}", parts.join(", "))
        } else if parts.is_empty() {
            "{ .. }".into()
        } else {
            format!("{{ {}, .. }}", parts.join(", "))
        }
    }
}
