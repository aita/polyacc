//! `diagnostic(CODE) Name(T, ...)`: the constructors of the built-in variant type `Diagnostic`,
//! which `#[check]` functions report (`error(d, msg)`), each with an optional code (`PC0101`); and
//! the report effect: which functions report, and that only `#[check]` functions call them.

use super::texpr::{Callee, TExpr, TExprKind};
use super::types::{Ctor, Payload, TypeDecl, TypeId, TypeKind, DIAGNOSTIC_TYPE};
use super::{DiagnosticInfo, Elab};
use crate::ast::{self, CtorArgs};
use crate::diag::Diagnostic;
use crate::span::Span;
use std::collections::HashSet;

/// `PC0101` -> ("PC", "0101")
fn split_code(code: &str) -> Option<(&str, &str)> {
    let k = code.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = code.split_at(k);
    let ok = !letters.is_empty() && letters.chars().all(|c| c.is_ascii_alphabetic()) && digits.chars().all(|c| c.is_ascii_digit());
    ok.then_some((letters, digits))
}

/// `DuplicateCase` -> `duplicate-case`
pub fn kebab_case(name: &str) -> String {
    let mut out = String::new();
    for (i, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

impl<'d> Elab<'d> {
    /// Register the type `Diagnostic` (before the user's types, which may mention it).
    pub(super) fn declare_diagnostic_type(&mut self, decls: &[&ast::DiagnosticDecl]) {
        if decls.is_empty() {
            return;
        }
        let id = self.types.add(TypeDecl { name: DIAGNOSTIC_TYPE.into(), span: Span::default(), kind: TypeKind::Pending, ctor: String::new(), builtin: true });
        self.diagnostic_type = Some(id);
    }

    /// The constructors and their codes (after the user's types are defined).
    pub(super) fn define_diagnostics(&mut self, decls: &[&ast::DiagnosticDecl]) {
        let Some(ty) = self.diagnostic_type else { return };
        // The first well-formed code fixes the prefix and the number of digits
        let mut shape: Option<(String, usize, Span)> = None;
        // Constructors are added one by one, so that a duplicate one points at the first
        self.types.decls[ty.0 as usize].kind = TypeKind::Variant(vec![]);
        let n_ctors = |e: &Self| match &e.types.get(ty).kind {
            TypeKind::Variant(cs) => cs.len(),
            _ => 0,
        };
        for d in decls {
            let mut ok = true;
            if let Some(code) = &d.code {
                match split_code(&code.node) {
                    None => {
                        let e = Diagnostic::error(code.span, format!("malformed diagnostic code `{}`", code.node))
                            .note("a code is letters followed by digits, as in `PC0101`");
                        self.diags.push(e);
                        ok = false;
                    }
                    Some((letters, digits)) => match &shape {
                        None => shape = Some((letters.to_string(), digits.len(), code.span)),
                        Some((l, n, sp)) if l != letters || *n != digits.len() => {
                            let e = Diagnostic::error(code.span, format!("diagnostic code `{}` does not have the form of the others", code.node))
                                .label(*sp, format!("the first code has the letters `{}` and {} digits", l, n))
                                .note("all the codes of a spec have the same letters and the same number of digits");
                            self.diags.push(e);
                            ok = false;
                        }
                        Some(_) => {}
                    },
                }
                if let Some(prev) = self.diagnostics.iter().find(|x| x.code.as_deref() == Some(code.node.as_str())) {
                    let e = Diagnostic::error(code.span, format!("diagnostic code `{}` is used twice", code.node)).label(prev.code_span, "first used here");
                    self.diags.push(e);
                    ok = false;
                }
            }
            let c = &d.ctor;
            if !self.claim_ctor(&c.name) {
                continue;
            }
            let payload = match &c.args {
                CtorArgs::None => Payload::None,
                CtorArgs::Tuple(ts) => Payload::Tuple(ts.iter().map(|t| self.resolve_type(t)).collect()),
                CtorArgs::Record(fs) => Payload::Record(self.resolve_fields(fs)),
            };
            let k = n_ctors(self);
            self.types.ctors.insert(c.name.node.clone(), (ty, k));
            if let TypeKind::Variant(cs) = &mut self.types.decls[ty.0 as usize].kind {
                cs.push(Ctor { name: c.name.node.clone(), span: c.name.span, payload });
            }
            if ok {
                self.diagnostics.push(DiagnosticInfo {
                    name: c.name.node.clone(),
                    code: d.code.as_ref().map(|c| c.node.clone()),
                    ctor: k,
                    span: c.name.span,
                    code_span: d.code.as_ref().map_or(c.name.span, |c| c.span),
                });
            }
        }
    }

    /// A diagnostic that no function or action builds is a warning (a check that was forgotten).
    pub(super) fn unused_diagnostics(&mut self) {
        let Some(ty) = self.diagnostic_type else { return };
        let mut used: HashSet<usize> = HashSet::new();
        fn walk(e: &TExpr, ty: TypeId, used: &mut HashSet<usize>) {
            if let TExprKind::Ctor { ty: t, ctor, .. } = &e.kind {
                if *t == ty {
                    used.insert(*ctor);
                }
            }
            for k in e.children() {
                walk(k, ty, used);
            }
        }
        for f in &self.funs {
            walk(&f.body, ty, &mut used);
        }
        for r in &self.rules {
            for a in &r.alts {
                walk(&a.action, ty, &mut used);
            }
        }
        for (e, _) in self.effect_exprs() {
            walk(e, ty, &mut used);
        }
        for d in &self.diagnostics {
            if !used.contains(&d.ctor) && !self.spec.imported(d.span) {
                self.diags.warning(d.span, format!("diagnostic `{}` is never reported", d.name));
            }
        }
    }
}

/// Whether `e` reports: calls a function that reports (`reports[f]`), or, with `direct`, a report
/// operation; and where (the first such call).
pub(super) fn reporting_call(e: &TExpr, reports: &[bool], direct: bool) -> Option<Span> {
    if let TExprKind::Call(c, _) = &e.kind {
        match c {
            Callee::Report(_) if direct => return Some(e.span),
            Callee::Fun(f) if reports[*f] => return Some(e.span),
            _ => {}
        }
    }
    e.children().into_iter().find_map(|k| reporting_call(k, reports, direct))
}

/// The guards in `e` (they must not report)
fn guards<'e>(e: &'e TExpr, out: &mut Vec<&'e TExpr>) {
    if let TExprKind::Match(_, arms) = &e.kind {
        out.extend(arms.iter().filter_map(|a| a.guard.as_ref()));
    }
    for k in e.children() {
        guards(k, out);
    }
}

impl<'d> Elab<'d> {
    /// The report effect: infer which functions report (through any chain of calls), then check
    /// that only `#[check]` functions and the functions they call do. Actions, `#[missing]`
    /// values and tests are checked as they are elaborated (they cannot call `error(...)`
    /// directly); here, their calls of functions that report, and guards.
    pub(super) fn report_effects(&mut self) {
        let n = self.funs.len();
        let mut reports = vec![false; n];
        // A check function takes the collector of reports, whether or not it reports
        for r in &self.rules {
            if let Some(f) = r.check {
                reports[f] = true;
            }
        }
        loop {
            let mut changed = false;
            for i in 0..n {
                if !reports[i] && reporting_call(&self.funs[i].body, &reports, true).is_some() {
                    reports[i] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for (f, r) in self.funs.iter_mut().zip(&reports) {
            f.reports = *r;
        }
        let note = "reports are only allowed in a `#[check]` function and the functions it calls";
        // Report operations called directly outside functions were reported during elaboration
        let mut guards_in = Vec::new();
        let mut bad: Vec<(Span, &str)> = Vec::new();
        for r in &self.rules {
            for a in &r.alts {
                guards(&a.action, &mut guards_in);
            }
        }
        for g in &guards_in {
            bad.extend(reporting_call(g, &reports, false).map(|sp| (sp, "a guard cannot report diagnostics")));
        }
        let mut guards_fn = Vec::new();
        for f in &self.funs {
            guards(&f.body, &mut guards_fn);
        }
        for g in &guards_fn {
            bad.extend(reporting_call(g, &reports, true).map(|sp| (sp, "a guard cannot report diagnostics")));
        }
        for r in &self.rules {
            for a in &r.alts {
                bad.extend(reporting_call(&a.action, &reports, false).map(|sp| (sp, "this calls a function that reports diagnostics")));
            }
        }
        self.effect_reports(&reports, &mut bad);
        for t in &self.tests {
            if let super::TestExpectInfo::Value(e) = &t.expect {
                bad.extend(reporting_call(e, &reports, false).map(|sp| (sp, "this calls a function that reports diagnostics")));
            }
        }
        let mut seen = std::collections::HashSet::new();
        let bad: Vec<(Span, String)> = bad.into_iter().filter(|(sp, _)| seen.insert((sp.lo, sp.hi))).map(|(sp, m)| (sp, m.to_string())).collect();
        for (sp, m) in bad {
            self.diags.push(Diagnostic::error(sp, m).note(note));
        }
    }
}
