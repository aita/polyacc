//! `polyacc fmt`: the formatter of spec files. The style is described in docs/DESIGN.md §3.10.
//!
//! - [`doc`]: a Wadler-style document algebra (groups and nesting) and its renderer, which also
//!   aligns trailing comments;
//! - [`comments`]: the comments of a spec, found between the tokens;
//! - [`printer`]: the AST, with the source for spellings, comments and parentheses, to a document.

pub mod comments;
pub mod doc;
pub mod printer;

use crate::diag::Diagnostics;

/// The default line width
pub const DEFAULT_WIDTH: usize = 100;

/// Format a spec. A spec with syntax errors is not formatted: its diagnostics are returned.
pub fn format(src: &str, width: usize) -> Result<String, Diagnostics> {
    let mut diags = Diagnostics::new();
    let toks = crate::lexer::lex(src, &mut diags);
    let spec = crate::parser::parse(toks.clone(), &mut diags);
    match spec {
        Some(spec) if !diags.has_errors() => Ok(printer::print(src, &toks, &spec, width)),
        _ => {
            diags.sort();
            Err(diags)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(src: &str) -> String {
        fmt_w(src, DEFAULT_WIDTH)
    }

    fn fmt_w(src: &str, width: usize) -> String {
        let out = format(src, width).unwrap_or_else(|d| panic!("{:?}", d));
        assert_eq!(format(&out, width).unwrap(), out, "not idempotent");
        out
    }

    #[test]
    fn actions_align_one_past_the_longest_right_hand_side() {
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | a=e \"+\" b=e { Add(a, b) }\n  | \"(\" e=e \")\"   { e }\n";
        assert_eq!(
            fmt(src),
            "grammar G\nrule e =\n  | n=NUM       { Num(n) }\n  | a=e \"+\" b=e { Add(a, b) }\n  | \"(\" e=e \")\" { e }\n"
        );
    }

    #[test]
    fn a_long_right_hand_side_puts_its_action_under_the_column() {
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"let\" x=IDENT \"=\" v=expr \"in\" b=expr \"where\" ds=separated_list(\",\", def) { Let(x, v, b, ds) }\n  | x=IDENT { Var(x) }\n";
        assert_eq!(
            fmt(src),
            "grammar G\nrule e =\n  | n=NUM   { Num(n) }\n  | \"let\" x=IDENT \"=\" v=expr \"in\" b=expr \"where\" ds=separated_list(\",\", def)\n            { Let(x, v, b, ds) }\n  | x=IDENT { Var(x) }\n"
        );
    }

    #[test]
    fn an_action_too_long_for_the_column_goes_to_the_fixed_column() {
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | a=expression \"+\" b=expression { Call(f, [a, b], Some(Rec { name: \"a long name\", value: a, other: b })) }\n";
        assert_eq!(
            fmt(src),
            "grammar G\nrule e =\n  | n=NUM                         { Num(n) }\n  | a=expression \"+\" b=expression\n      { Call(f, [a, b], Some(Rec { name: \"a long name\", value: a, other: b })) }\n"
        );
    }

    #[test]
    fn rules_and_rows_written_on_one_line_stay_so() {
        let src = "grammar G\nrule op = | \"+\" { Add } | \"-\" { Sub }\nrule e =\n  | \"*\" { Mul } | \"/\" { Div }\n  | \"%\" { Mod } | \"^\" { Pow }\n";
        assert_eq!(fmt(src), src);
        // Too long: one alternative per line
        assert_eq!(fmt_w("grammar G\nrule e = | s=STR { s } | x=Y { 1 }\n", 20), "grammar G\nrule e =\n  | s=STR { s }\n  | x=Y   { 1 }\n");
    }

    #[test]
    fn multi_line_actions_start_at_the_column() {
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | w=WORD { match w with\n    | \"zero\" -> Num(0)\n    | _ -> Word(w) }\n";
        assert_eq!(
            fmt(src),
            "grammar G\nrule e =\n  | n=NUM  { Num(n) }\n  | w=WORD { match w with\n             | \"zero\" -> Num(0)\n             | _ -> Word(w) }\n"
        );
    }

    #[test]
    fn comments_are_kept_in_place() {
        let src = "// head\ngrammar G // g\n\ntype R = { a: int,   // field a\n  b: string }\ntype E =\n  | A // a\n  | Bee(int) // b\n\n// before\nrule e =\n  | #[when(f)]  // the attribute\n    n=NUM { Num(n) } // num\n  // leading\n  | /* inside */ x=X { x }\n";
        assert_eq!(
            fmt(src),
            "// head\ngrammar G  // g\n\ntype R = {\n  a: int,  // field a\n  b: string,\n}\ntype E =\n  | A         // a\n  | Bee(int)  // b\n\n// before\nrule e =\n  | #[when(f)]        // the attribute\n    n=NUM { Num(n) }  // num\n  // leading\n  /* inside */\n  | x=X   { x }\n"
        );
    }

    #[test]
    fn literals_and_parentheses_are_kept() {
        let src = "grammar G\nfn f(x: List<int>) -> string = match x with [] -> \"a\\tb // c\" | [y, ..ys] -> (match ys with [] -> \"\\\"\" | _ -> \"1\") | _ -> \"2\"\n";
        assert_eq!(
            fmt(src),
            "grammar G\nfn f(x: List<int>) -> string =\n  match x with [] -> \"a\\tb // c\" | [y, ..ys] -> (match ys with [] -> \"\\\"\" | _ -> \"1\") | _ -> \"2\"\n"
        );
    }

    #[test]
    fn token_patterns_align_within_a_run() {
        let src = "grammar G\ntoken NUM(int) = /[0-9]+/\ntoken IDENT(string) = /[a-z]+/  // names\n\ntoken X = /x/\n";
        assert_eq!(fmt(src), "grammar G\ntoken NUM(int)      = /[0-9]+/\ntoken IDENT(string) = /[a-z]+/  // names\n\ntoken X = /x/\n");
    }

    #[test]
    fn syntax_errors_are_reported() {
        assert!(format("grammar G\nrule e = | { 1\n", DEFAULT_WIDTH).is_err());
    }
}
