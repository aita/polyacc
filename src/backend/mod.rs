//! Code generation: per-language emitters and naming shared across languages.

pub mod c;
pub mod cpp;
pub mod go;
pub mod java;
pub mod layout;
pub mod ocaml;
pub mod python;
pub mod rust;
pub mod ts;

use crate::elab::Checked;
use crate::grammar::Grammar;
use std::collections::HashSet;

/// One generated file.
pub struct OutputFile {
    pub path: String,
    pub contents: String,
}

/// The code of a runtime without the parts that the parser does not need: from a comment
/// `#if name` to `#end` if `on` does not have the name, and with `#if !name` if it has it. Such parts do not nest.
pub fn select(code: &str, on: &[&str]) -> String {
    let mut out = String::with_capacity(code.len());
    let mut keep = true;
    for line in code.split_inclusive('\n') {
        let mark = ["//", "#", "/*", "(*"].iter().find_map(|c| line.trim_start().strip_prefix(c)).unwrap_or("").trim_start();
        let mark = mark.strip_prefix('#').unwrap_or("").trim_end().trim_end_matches(['*', '/', ')']).trim_end();
        if mark == "end" {
            keep = true;
        } else if let Some(name) = mark.strip_prefix("if ") {
            keep = match name.strip_prefix('!') {
                Some(name) => !on.contains(&name),
                None => on.contains(&name),
            };
        } else if keep {
            out.push_str(line);
        }
    }
    out
}

/// The parts of the runtimes (`select`) that a spec needs
pub fn parts(c: &Checked) -> Vec<&'static str> {
    if c.locales.is_empty() { vec![] } else { vec!["locale"] }
}

/// Identifier names for terminals (`EOF`, `ERROR`, `NUM`, `PLUS`, `LET`, ...). Shared by all languages.
pub fn terminal_idents(g: &Grammar, c: &Checked) -> Vec<String> {
    let mut used: HashSet<String> = HashSet::new();
    let mut out = vec!["EOF".to_string(), "ERROR".to_string()];
    used.insert("EOF".into());
    used.insert("ERROR".into());
    // Reserve named tokens first
    for t in &c.tokens {
        if let Some(n) = &t.name {
            used.insert(n.clone());
            used.insert(format!("{}_", n));
        }
    }
    for t in &c.tokens {
        let id = match &t.name {
            // (These name the terminals of every grammar)
            Some(n) if n == "EOF" || n == "ERROR" => format!("{}_", n),
            Some(n) => n.clone(),
            None => {
                let lit = t.literal.clone().unwrap_or_default();
                let base = literal_ident(&lit);
                let mut cand = base.clone();
                if used.contains(&cand) {
                    cand = format!("KW_{}", base);
                }
                let mut k = 2;
                while used.contains(&cand) {
                    cand = format!("{}_{}", base, k);
                    k += 1;
                }
                used.insert(cand.clone());
                cand
            }
        };
        out.push(id);
    }
    debug_assert_eq!(out.len(), g.terminals.len());
    out
}

fn literal_ident(lit: &str) -> String {
    if !lit.is_empty() && lit.chars().next().unwrap().is_ascii_alphabetic() && lit.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return lit.to_ascii_uppercase();
    }
    let parts: Vec<String> = lit
        .chars()
        .map(|c| {
            match c {
                '+' => "PLUS",
                '-' => "MINUS",
                '*' => "STAR",
                '/' => "SLASH",
                '%' => "PERCENT",
                '(' => "LPAREN",
                ')' => "RPAREN",
                '[' => "LBRACKET",
                ']' => "RBRACKET",
                '{' => "LBRACE",
                '}' => "RBRACE",
                ',' => "COMMA",
                ';' => "SEMI",
                ':' => "COLON",
                '.' => "DOT",
                '=' => "EQ",
                '<' => "LT",
                '>' => "GT",
                '!' => "BANG",
                '?' => "QUESTION",
                '&' => "AMP",
                '|' => "BAR",
                '^' => "CARET",
                '~' => "TILDE",
                '@' => "AT",
                '#' => "HASH",
                '$' => "DOLLAR",
                '\\' => "BACKSLASH",
                '\'' => "QUOTE",
                '"' => "DQUOTE",
                '`' => "BACKTICK",
                c if c.is_ascii_alphanumeric() || c == '_' => return c.to_ascii_uppercase().to_string(),
                c => return format!("U{:X}", c as u32),
            }
            .to_string()
        })
        .collect();
    // Runs of alphanumerics are kept together: "a+" -> A_PLUS
    let mut out = String::new();
    let mut prev_word = false;
    for p in parts {
        let is_char = p.len() == 1;
        if !out.is_empty() && !(is_char && prev_word) {
            out.push('_');
        }
        out.push_str(&p);
        prev_word = is_char;
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        out.insert_str(0, "T_");
    }
    out
}

pub fn snake_case(s: &str) -> String {
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if i > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

pub fn camel_case(s: &str) -> String {
    s.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            let f = c.next().unwrap().to_ascii_uppercase();
            std::iter::once(f).chain(c).collect::<String>()
        })
        .collect()
}

/// Multiplier of each feature's value in the configuration number (the first feature is most significant)
/// A sparse table packed by row displacement: row `r`, column `c` is at `base[r] + c` if
/// `check[base[r] + c] == r`. The arrays are long enough for every column of every row, so a
/// lookup needs no bounds check of its own.
pub struct Comb {
    pub base: Vec<usize>,
    pub check: Vec<i64>,
    pub value: Vec<i64>,
}

/// Pack rows of (column, value), columns below `width`, by first fit, longest rows first.
pub fn comb(rows: &[Vec<(usize, i64)>], width: usize) -> Comb {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&r| std::cmp::Reverse(rows[r].len()));
    let mut base = vec![0; rows.len()];
    let mut check: Vec<i64> = Vec::new();
    let mut value: Vec<i64> = Vec::new();
    let mut first_free: usize = 0;
    for r in order {
        let row = &rows[r];
        let mut b = first_free.saturating_sub(row.first().map_or(0, |&(c, _)| c));
        while !row.iter().all(|&(c, _)| check.get(b + c).is_none_or(|&x| x < 0)) {
            b += 1;
        }
        for &(c, v) in row {
            if check.len() <= b + c {
                check.resize(b + c + 1, -1);
                value.resize(b + c + 1, 0);
            }
            check[b + c] = r as i64;
            value[b + c] = v;
        }
        base[r] = b;
        while first_free < check.len() && check[first_free] >= 0 {
            first_free += 1;
        }
    }
    let len = base.iter().max().copied().unwrap_or(0) + width;
    if check.len() < len {
        check.resize(len, -1);
        value.resize(len, 0);
    }
    Comb { base, check, value }
}

/// The action table of a configuration as a comb: >= 0 shift, -1 accept, <= -2 reduce (production = -code - 2)
pub fn action_comb(g: &Grammar, t: &crate::grammar::lalr::Tables) -> Comb {
    use crate::grammar::lalr::Action;
    let rows: Vec<Vec<(usize, i64)>> = t
        .action
        .iter()
        .map(|row| {
            row.iter()
                .map(|(&term, a)| {
                    let code = match a {
                        Action::Shift(s) => *s as i64,
                        Action::Accept => -1,
                        Action::Reduce(p) => -(*p as i64) - 2,
                    };
                    (term, code)
                })
                .collect()
        })
        .collect();
    comb(&rows, g.terminals.len())
}

/// The goto table of a configuration as a comb
pub fn goto_comb(g: &Grammar, t: &crate::grammar::lalr::Tables) -> Comb {
    let rows: Vec<Vec<(usize, i64)>> = t.goto.iter().map(|row| row.iter().map(|(&n, &s)| (n, s as i64)).collect()).collect();
    comb(&rows, g.nonterms.len())
}

/// The table code of an action: >= 0 shift, -1 accept, <= -2 reduce (production = -code - 2)
pub fn action_code(a: &crate::grammar::lalr::Action) -> i64 {
    use crate::grammar::lalr::Action;
    match a {
        Action::Shift(s) => *s as i64,
        Action::Accept => -1,
        Action::Reduce(p) => -(*p as i64) - 2,
    }
}

/// GLR only: the actions besides the one in the action table, by (state, terminal). Empty without `#[glr]`.
pub fn glr_extra(c: &Checked, t: &crate::grammar::lalr::Tables) -> Vec<((usize, usize), Vec<i64>)> {
    if !c.glr {
        return vec![];
    }
    t.extra.iter().map(|(&k, v)| (k, v.iter().map(action_code).collect())).collect()
}

/// How messages name a rule: `#[name]`, or the rule name made readable; None for a group or a
/// standard rule, whose contents they show instead
fn rule_display(c: &Checked, r: usize) -> Option<String> {
    let rule = &c.rules[r];
    (!rule.anonymous).then(|| rule.display.clone().unwrap_or_else(|| crate::grammar::errors::humanize(&rule.name)))
}

/// How ambiguity reports name each nonterminal: `#[name]`, the rule name made readable, or the symbol
pub fn nonterm_names(c: &Checked, g: &Grammar) -> Vec<String> {
    g.nonterms
        .iter()
        .map(|n| match &n.kind {
            crate::grammar::NontermKind::Rule(r) if !c.rules[*r].anonymous => rule_display(c, *r).unwrap(),
            _ => format!("`{}`", n.name),
        })
        .collect()
}

pub fn feature_strides(c: &Checked) -> Vec<usize> {
    let mut out = vec![1; c.features.len()];
    for i in (0..c.features.len().saturating_sub(1)).rev() {
        out[i] = out[i + 1] * c.features[i + 1].arity();
    }
    out
}

/// What repairs and recovery need, shared by all configurations
pub struct RepairTables {
    /// For each terminal, -1 if a repair never inserts it, -2 if it has no value, -3 if it has one,
    /// which a repair with a value cannot make up, else the production computing its value. Empty with `#[glr]`: such a parser makes no repairs
    pub terms: Vec<i64>,
    /// The nonterminals a repair may insert, with their value's production
    pub nts: Vec<(usize, usize)>,
    /// `#[repair]`: whether to try repairs that keep the value. The others only look for more errors
    pub keep: bool,
    /// Whether a rule has the error symbol
    pub recovers: bool,
    /// For each terminal, 1 if it opens a bracket, -1 if it closes one, else 0
    pub brackets: Vec<i64>,
}

pub fn repair_tables(c: &Checked, g: &Grammar) -> RepairTables {
    let recovers = g.prods.iter().any(|p| p.rhs.contains(&crate::grammar::GSym::T(1)));
    let mut brackets = vec![0; g.terminals.len()];
    for (open, close) in crate::grammar::errors::bracket_pairs(g) {
        brackets[open] = 1;
        brackets[close] = -1;
    }
    if c.glr {
        return RepairTables { terms: vec![], nts: vec![], keep: false, recovers, brackets };
    }
    // Hidden terminals stand for tokens that pass a guard, which a repair cannot promise
    let mut terms: Vec<i64> = g.terminals.iter().map(|t| if t.guarded.is_some() { -1 } else if t.has_value { -3 } else { -2 }).collect();
    // Never end of input or error
    terms[0] = -1;
    terms[1] = -1;
    let mut nts = Vec::new();
    for &(s, p) in &g.missing {
        match s {
            crate::grammar::GSym::T(k) => terms[k] = p as i64,
            crate::grammar::GSym::N(n) => nts.push((n, p)),
        }
    }
    nts.sort();
    RepairTables { terms, nts, keep: c.repair, recovers, brackets }
}

/// Why a backend refuses a spec with effects or guarded terminals, if
/// it has no code for them.
pub fn effects_unsupported(c: &Checked, backend: &str) -> Vec<String> {
    let what = match (c.effects.is_empty(), c.guards.is_empty()) {
        (false, true) => Some("effects are"),
        (true, false) => Some("guarded terminals are"),
        (false, false) => Some("effects and guarded terminals are"),
        (true, true) => None,
    };
    what.into_iter().map(|x| format!("{} not supported by the {} backend yet", x, backend)).collect()
}

/// The text of a runtime for a parser with or without effects and guards. In a runtime,
///
/// ```text
/// //@fx
/// what a parser with effects or guards has
/// //@plain
/// //- what the others have in its place
/// //@end
/// ```
///
/// (`mark` is `//`, or what else starts a comment; `//@plain` and what follows it may be missing). So that
/// what a grammar does not use costs nothing, and the file is a program as it is: `polypact run` includes
/// that of Rust.
pub fn runtime(text: &str, mark: &str, fx: bool) -> String {
    let mut out = String::with_capacity(text.len());
    // Whether the lines are for all, for those with effects or for the others
    let mut part = None;
    for l in text.lines() {
        match l.trim_start().strip_prefix(mark) {
            Some("@fx") => part = Some(true),
            Some("@plain") => part = Some(false),
            Some("@end") => part = None,
            _ if part == Some(!fx) => {}
            Some(rest) if part == Some(false) => {
                let rest = rest.strip_prefix('-').unwrap_or_else(|| panic!("a line of a `plain` part is not a comment: {}", l));
                if !rest.is_empty() {
                    out.push_str(&l[..l.len() - l.trim_start().len()]);
                    out.push_str(rest.strip_prefix(' ').unwrap_or(rest));
                }
                out.push('\n');
            }
            _ => {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    assert!(part.is_none(), "a part of the runtime has no end");
    out
}

/// Per-state syntax error message data (see `grammar::errors`). Shared by all languages.
pub fn error_info(c: &Checked, g: &Grammar, t: &crate::grammar::lalr::Tables) -> crate::grammar::errors::ErrorInfo {
    // Terminals 0 and 1 are end of input and error; tokens follow in declaration order
    let mut literals: Vec<Option<String>> = vec![None, None];
    literals.extend(c.tokens.iter().map(|tk| tk.literal.clone()));
    let performs = |r: usize| c.rules[r].alts.iter().any(|a| !a.effects.is_empty());
    crate::grammar::errors::compute(g, t, &performs, &|r| rule_display(c, r), &literals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comb_finds_every_entry() {
        let rows: Vec<Vec<(usize, i64)>> = vec![vec![(0, 5), (3, 6)], vec![], vec![(1, 7), (2, 8), (3, 9)], vec![(0, 1)]];
        let c = super::comb(&rows, 4);
        for (r, row) in rows.iter().enumerate() {
            for col in 0..4 {
                let i = c.base[r] + col;
                let got = (c.check[i] == r as i64).then(|| c.value[i]);
                assert_eq!(got, row.iter().find(|&&(k, _)| k == col).map(|&(_, v)| v));
            }
        }
    }

    #[test]
    fn literal_names() {
        assert_eq!(literal_ident("+"), "PLUS");
        assert_eq!(literal_ident("=="), "EQ_EQ");
        assert_eq!(literal_ident("->"), "MINUS_GT");
        assert_eq!(literal_ident("let"), "LET");
        assert_eq!(literal_ident("é"), "UE9");
        assert_eq!(literal_ident("123"), "T_123");
        assert_eq!(literal_ident("1a"), "T_1A");
    }

    /// Names that begin like generated ones: adding `_` at the end until they do not went on forever
    #[test]
    fn names_like_generated_ones() {
        let src = "grammar A\nfeature with_mode\nfeature mode\ntype Tokens = Tokenish(int) | TokNUM\ntoken NUM(int) = /[0-9]+/ -> parse_int($text)\ntoken \"x\"\nstart main\nrule main =\n  \
                   | n=NUM -> Tokenish(n)\n  | #[when(with_mode)] \"x\" -> TokNUM\n  | #[when(mode)] \"x\" \"x\" -> TokNUM\n";
        let (c, (g, v)) = {
            let out = crate::check("a.polypact", src);
            (out.checked.unwrap(), out.grammar.unwrap())
        };
        let go = go::generate(&c, &g, &v).contents;
        assert!(go.contains("type Tokens interface") && go.contains("type Tokenish struct") && go.contains("type TokNUM_ struct"));
        let cpp = &cpp::generate(&c, &g, &v)[0].contents;
        assert!(cpp.contains("bool mode = false;") && cpp.contains("bool with_mode_ = false;"));
    }

    #[test]
    fn cases() {
        assert_eq!(snake_case("MyLang"), "my_lang");
        assert_eq!(camel_case("else_part"), "ElsePart");
    }
}
