//! Code generation: per-language emitters and naming shared across languages.

pub mod c;
pub mod go;
pub mod python;
pub mod rust;

use crate::elab::Checked;
use crate::grammar::Grammar;
use std::collections::HashSet;

/// One generated file.
pub struct OutputFile {
    pub path: String,
    pub contents: String,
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
        }
    }
    for t in &c.tokens {
        let id = match &t.name {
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
pub fn feature_strides(c: &Checked) -> Vec<usize> {
    let mut out = vec![1; c.features.len()];
    for i in (0..c.features.len().saturating_sub(1)).rev() {
        out[i] = out[i + 1] * c.features[i + 1].arity();
    }
    out
}

/// Per-state syntax error message data (see `grammar::errors`). Shared by all languages.
pub fn error_info(c: &Checked, g: &Grammar, t: &crate::grammar::lalr::Tables) -> crate::grammar::errors::ErrorInfo {
    // Terminals 0 and 1 are end of input and error; tokens follow in declaration order
    let mut literals: Vec<Option<String>> = vec![None, None];
    literals.extend(c.tokens.iter().map(|tk| tk.literal.clone()));
    crate::grammar::errors::compute(g, t, &|r| c.rules[r].display.clone().unwrap_or_else(|| crate::grammar::errors::humanize(&c.rules[r].name)), &literals)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_names() {
        assert_eq!(literal_ident("+"), "PLUS");
        assert_eq!(literal_ident("=="), "EQ_EQ");
        assert_eq!(literal_ident("->"), "MINUS_GT");
        assert_eq!(literal_ident("let"), "LET");
        assert_eq!(literal_ident("é"), "UE9");
    }

    #[test]
    fn cases() {
        assert_eq!(snake_case("MyLang"), "my_lang");
        assert_eq!(camel_case("else_part"), "ElsePart");
    }
}
