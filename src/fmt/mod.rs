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
    let spec = crate::parser::parse_part(toks.clone(), &mut diags);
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
    fn an_action_too_long_for_its_line_goes_under_the_column() {
        // The long alternative's action would break at its own column: it does not set the
        // column, and goes on the next line, under the others'
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | a=expression \"+\" b=expression { Call(f, [a, b], Some(Rec { name: \"a long name\", value: a, other: b })) }\n";
        assert_eq!(
            fmt(src),
            "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | a=expression \"+\" b=expression\n          { Call(f, [a, b], Some(Rec { name: \"a long name\", value: a, other: b })) }\n"
        );
    }

    #[test]
    fn an_action_on_the_next_line_breaks_at_the_column_if_it_must() {
        // As many lines at the column as at column 6: at the column
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"a\" \"long\" \"right\" \"hand\" \"side\" \"here\" { Call(aaaaaaaa, bbbbbbbbbb, cccccccccccc) }\n";
        assert_eq!(
            fmt_w(src, 40),
            "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"a\" \"long\" \"right\" \"hand\" \"side\"\n    \"here\"\n          { Call(\n              aaaaaaaa,\n              bbbbbbbbbb,\n              cccccccccccc\n            ) }\n"
        );
        // A `match` written over several lines too
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"a\" \"long\" \"right\" \"hand\" \"side\" \"here\" { match n with\n  | 1 -> One | _ -> Other }\n";
        assert_eq!(
            fmt_w(src, 40),
            "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"a\" \"long\" \"right\" \"hand\" \"side\"\n    \"here\"\n          { match n with\n            | 1 -> One\n            | _ -> Other }\n"
        );
        // One line at column 6, several at the column: at column 6
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"a\" \"long\" \"right\" \"hand\" \"side\" \"here\" { Call(aaaaaaa, bbbbbbb, ccccc) }\n";
        assert_eq!(
            fmt_w(src, 40),
            "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"a\" \"long\" \"right\" \"hand\" \"side\"\n    \"here\"\n      { Call(aaaaaaa, bbbbbbb, ccccc) }\n"
        );
    }

    #[test]
    fn a_wrapped_right_hand_side_continues_under_its_first_symbol() {
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"let\" x=IDENT \"=\" v=expr \"in\" b=expr \"where\" ds=separated_list(\",\", def) \"end\" { Let(x, v, b, ds) }\n";
        assert_eq!(
            fmt_w(src, 60),
            "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"let\" x=IDENT \"=\" v=expr \"in\" b=expr \"where\"\n    ds=separated_list(\",\", def) \"end\"\n          { Let(x, v, b, ds) }\n"
        );
        // After attributes on a line of their own, likewise
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | #[when(f)]\n    \"let\" x=IDENT \"=\" v=expr \"in\" b=expr \"where\" ds=separated_list(\",\", def) { Let(x, v, b, ds) }\n";
        assert_eq!(
            fmt_w(src, 60),
            "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | #[when(f)]\n    \"let\" x=IDENT \"=\" v=expr \"in\" b=expr \"where\"\n    ds=separated_list(\",\", def)\n          { Let(x, v, b, ds) }\n"
        );
    }

    #[test]
    fn suffixes_and_groups() {
        let src = "grammar G\nimport   \"a.polyacc\"\nrule e =\n  | xs=( \",\"   x=NUM? { x } |\"-\"{1})*  ys = list( IDENT ) { f(xs,ys) }\n  | (( \"a\" ) |  )+ { 1 }\n";
        let src = src.replace(" |  )+", " | \"b\" )+");
        assert_eq!(
            fmt(&src),
            "grammar G\nimport \"a.polyacc\"\nrule e =\n  | xs=(\",\" x=NUM? { x } | \"-\" { 1 })* ys=list(IDENT) { f(xs, ys) }\n  | ((\"a\") | \"b\")+                                    { 1 }\n"
        );
        // Between the symbols of a group too, a line may end
        let src = "grammar G\nrule e =\n  | \"start\" xs=(\"a\" x=IDENT { x } | \"other\" y=IDENT { y })* { xs }\n";
        assert_eq!(
            fmt_w(src, 40),
            "grammar G\nrule e =\n  | \"start\" xs=(\"a\" x=IDENT { x }\n    | \"other\" y=IDENT { y })*\n      { xs }\n"
        );
        // A comment in a group goes where others in the right-hand side do
        let src = "grammar G\nrule e =\n  | xs=(\"a\"  // one\n    | \"b\" /* two */)* { xs }\n";
        assert_eq!(fmt(src), "grammar G\nrule e =\n  // one\n  /* two */\n  | xs=(\"a\" | \"b\")* { xs }\n");
    }

    #[test]
    fn a_file_without_a_grammar_line() {
        assert_eq!(fmt("// A part\nimport \"b.polyacc\"\n\ntoken  \"a\"\n"), "// A part\nimport \"b.polyacc\"\n\ntoken \"a\"\n");
    }

    #[test]
    fn a_rule_without_a_column_takes_its_neighbours() {
        // Like `def` in examples/calc/calc.polyacc: its only alternative is too long to set a column
        let rule_b = "rule b =\n  | \"def\" f=IDENT \"(\" ps=separated_list(\",\", IDENT) \")\" \"=\" body=expression \";\" { Def { name: f, params: ps } }\n";
        let src = "grammar G\nrule a =\n  | x=IDENT { Var(x) }\n  | \"(\" x=a \")\" { x }\n".to_string() + rule_b;
        assert_eq!(
            fmt(&src),
            "grammar G\nrule a =\n  | x=IDENT     { Var(x) }\n  | \"(\" x=a \")\" { x }\nrule b =\n  | \"def\" f=IDENT \"(\" ps=separated_list(\",\", IDENT) \")\" \"=\" body=expression \";\"\n                { Def { name: f, params: ps } }\n"
        );
        // The nearest rule after it if none comes before
        let src = format!("grammar G\n{}", rule_b) + "rule a =\n  | x=IDENT     { Var(x) }\n";
        assert!(fmt(&src).contains("\";\"\n            { Def"), "{}", fmt(&src));
        // Column 6 if no rule has a column
        let src = format!("grammar G\n{}", rule_b);
        assert!(fmt(&src).contains("\";\"\n      { Def"), "{}", fmt(&src));
        // A rule on one line has none, comments before it or not (they counted as the first
        // alternative's, which made it a rule of several lines)
        let src = format!("grammar G\n// a comment\nrule a = | x=IDENT {{ Var(x) }}\n{}", rule_b);
        assert!(fmt(&src).contains("\";\"\n      { Def"), "{}", fmt(&src));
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
    fn diagnostic_declarations_keep_their_comments() {
        // The declaration was printed from its source text with the spaces collapsed: a line
        // comment inside swallowed the rest of it
        let src = "grammar G\ndiagnostic /* a */ (PC0101) // b\n  Name(int, /* c */ string)\ndiagnostic(PC0102) Other { what: string, // w\n n: int }\nstart s\n";
        assert_eq!(
            fmt(src),
            "grammar G\n/* a */\n// b\n/* c */\ndiagnostic(PC0101) Name(int, string)\n// w\ndiagnostic(PC0102) Other { what: string, n: int }\nstart s\n"
        );
        // Too long: broken like a constructor
        assert_eq!(fmt_w("grammar G\ndiagnostic(PC0101) Name { what: string, n: int }\n", 30), "grammar G\ndiagnostic(PC0101) Name {\n  what: string,\n  n: int,\n}\n");
    }

    #[test]
    fn comments_at_the_end_keep_their_blank_lines() {
        // A blank line was always added before them, and another for a blank line in the source
        assert_eq!(fmt("grammar G\nstart s\n// end\n"), "grammar G\nstart s\n// end\n");
        assert_eq!(fmt("grammar G\nstart s\n\n\n// end\n/* e2 */"), "grammar G\nstart s\n\n// end\n/* e2 */\n");
    }

    #[test]
    fn comments_before_a_closing_bracket_stay_inside() {
        // They went to the end of the file, or before the next alternative
        let src = "grammar G\nfn f(x: int) -> int = g(x, [1, 2 // two\n], P { a: 1 // one\n}, h(\n// nothing\n), error(D, \"m\", // why\n loc: l // where\n))\n";
        assert_eq!(
            fmt(src),
            "grammar G\nfn f(x: int) -> int =\n  g(\n    x,\n    [\n      1,\n      2  // two\n    ],\n    P {\n      a: 1,  // one\n    },\n    h(\n      // nothing\n    ),\n    error(\n      D,\n      \"m\",    // why\n      loc: l  // where\n    )\n  )\n"
        );
        let src = "grammar G\nrule e =\n  | x=X { Bad(x.message\n// c\n) }\n  | y=Y { y }\n";
        assert_eq!(fmt(src), "grammar G\nrule e =\n  | x=X { Bad(\n            x.message\n            // c\n          ) }\n  | y=Y { y }\n");
    }

    #[test]
    fn comments_inside_attributes_and_one_line_declarations_go_before_them() {
        // They went before the next declaration, with their blank lines, which changed the
        // alignment blocks of a second formatting
        let src = "#[glr // g\n]\ngrammar G\n#[when( /* w */ f)] token A /* a */ = /a/\nextern f(int, /* t */ string) -> int\nfn g(x: /* x */ int) -> int = x\ntest s /* t */ \"x\" fails /* f */ \"msg\"\nstart /* s */ s\n";
        assert_eq!(
            fmt(src),
            "// g\n#[glr]\ngrammar G\n/* w */\n#[when(f)]\n/* a */\ntoken A = /a/\n/* t */\nextern f(int, string) -> int\n/* x */\nfn g(x: int) -> int = x\n/* t */\n/* f */\ntest s \"x\" fails \"msg\"\n/* s */\nstart s\n"
        );
        let src = "grammar G\ntoken A = /a/ // a\n#[when(\n\n// far\nf)]\ntoken BB = /b/ // b\n";
        assert_eq!(fmt(src), "grammar G\ntoken A  = /a/  // a\n// far\n#[when(f)]\ntoken BB = /b/  // b\n");
    }

    #[test]
    fn rows_of_alternatives_refilled_keep_their_comments() {
        // Refilling rows that did not fit dropped the comments between them
        let src = "grammar G\nrule s =\n  | A { 1 } | B { 2 }\n  // c\n  | C { 3 } | D { 4 } | E { 5 } // e\n  | F { 6 } | G { 7 }\n";
        assert_eq!(
            fmt_w(src, 30),
            "grammar G\nrule s =\n  | A { 1 } | B { 2 }\n  // c\n  | C { 3 } | D { 4 }\n  | E { 5 }  // e\n  | F { 6 } | G { 7 }\n"
        );
    }

    #[test]
    fn long_heads_and_patterns_break() {
        // Patterns and the heads of `fn` and `extern` were never broken, however long; a
        // pattern breaks only when the arm's body on the next line does not make room
        let src = "grammar G\nextern pick((int, string), List<Option<V>>) -> Pair\nfn rev_onto(acc: List<string>, xs: List<string>) -> List<string> = match xs with [] -> acc | [x, ..rest] -> rev_onto([x, ..acc], rest)\nfn g(s: S) -> int = match s with Circle(x) | Rect { w: x, h: y } -> x | Rect { w: wwwwwwwwww, h: hhhhhhhhhhhhh, depth: ddddd } -> 1\n";
        assert_eq!(
            fmt_w(src, 40),
            "grammar G\nextern pick(\n  (int, string),\n  List<Option<V>>\n) -> Pair\nfn rev_onto(\n  acc: List<string>,\n  xs: List<string>\n) -> List<string> =\n  match xs with\n  | [] -> acc\n  | [x, ..rest] ->\n      rev_onto([x, ..acc], rest)\nfn g(s: S) -> int =\n  match s with\n  | Circle(x) | Rect { w: x, h: y } -> x\n  | Rect {\n    w: wwwwwwwwww,\n    h: hhhhhhhhhhhhh,\n    depth: ddddd\n  } -> 1\n"
        );
    }

    #[test]
    fn a_constructor_too_long_for_a_refilled_row_breaks() {
        // Refilling a row of constructors put one too long for the line on a line of its own,
        // unbroken; a second formatting broke it
        assert_eq!(
            fmt_w("grammar G\ntype E = | N(int) | If(E, E, Option<E>) | Eq(E, E)\n", 20),
            "grammar G\ntype E =\n  | N(int)\n  | If(\n      E,\n      E,\n      Option<E>\n    )\n  | Eq(E, E)\n"
        );
    }

    #[test]
    fn comments_between_attributes_and_their_declaration_stay_there() {
        // They went after `grammar G`, or into the rule before its first alternative
        let src = "#[glr]\n// before grammar\ngrammar G\n#[inline]\n// c\nrule x = | A { 1 }\n";
        assert_eq!(fmt(src), src);
    }

    #[test]
    fn huge_widths_do_not_overflow() {
        // The alignment cap, 3/5 of the width, overflowed
        let src = "grammar G\nrule e =\n  | n=NUM { Num(n) }\n  | \"(\" e=e \")\" { e }  // paren\n";
        assert_eq!(fmt_w(src, usize::MAX), fmt_w(src, 1000));
    }

    #[test]
    fn sequences_break_into_one_part_per_line() {
        // `a; b; c` nests as `a; (b; c)`: the inner group stayed on one line
        let src = "grammar G\nfn f(t: T) -> int = match t with | L -> unit(t); unit(t); 4 | N -> (unit(t); 1); 2\n";
        assert_eq!(
            fmt_w(src, 24),
            "grammar G\nfn f(t: T) -> int =\n  match t with\n  | L ->\n      unit(t);\n      unit(t);\n      4\n  | N -> (unit(t); 1); 2\n"
        );
    }

    #[test]
    fn a_trailing_block_comment_over_several_lines_adds_no_blank_line() {
        // It was followed by a line break of its own, and then the item's
        let src = "grammar G\ntoken A = /a/ /* x\n y */\ntoken B = /b/\nrule s =\n  | A { 1 } /* m\n  n */\n  | B { 2 }\n";
        assert_eq!(fmt(src), "grammar G\ntoken A = /a/  /* x\n y */\ntoken B = /b/\nrule s =\n  | A { 1 }  /* m\n  n */\n  | B { 2 }\n");
    }

    #[test]
    fn integer_operators_keep_their_parentheses_and_spacing() {
        // `|` in a match arm must stay parenthesized (it would end the arm); `/` and `%` are
        // operators only right after an operand, and `%name` at the start of a line is a
        // directive: broken chains print `% ` with a space
        let src = "grammar G\nfn f(x: int, k: K) -> int = match k with A -> (x | 1) & (x ^ 2) | B -> x/2 %(3 - -x) | C -> -(x << 1) >> ~x\n";
        assert_eq!(
            fmt_w(src, 16),
            "grammar G\nfn f(\n  x: int,\n  k: K\n) -> int =\n  match k with\n  | A ->\n      (x | 1)\n        & (x\n             ^ 2)\n  | B ->\n      x / 2\n        % (3\n             - -x)\n  | C ->\n      -(x << 1)\n        >> ~x\n"
        );
        assert_eq!(fmt(src), "grammar G\nfn f(x: int, k: K) -> int =\n  match k with A -> (x | 1) & (x ^ 2) | B -> x / 2 % (3 - -x) | C -> -(x << 1) >> ~x\n");
    }

    #[test]
    fn effects_handlers_and_guards() {
        let src = "grammar G\neffect E = | a(int)->() | b()->int\neffect F =\n | c(int)->() // c\n | d()->int\nhandler H:E\n state s:int=0 // zero\n | a(n)->((),n)\n | b()->(s,s+1)\nrule r = | n=X if f(n)&&n>1 /* why */ \"x\" { n } | Y { 0 }\n";
        assert_eq!(
            fmt(src),
            "grammar G\neffect E = | a(int) -> () | b() -> int\neffect F =\n  | c(int) -> ()  // c\n  | d() -> int\nhandler H : E\n  state s: int = 0  // zero\n  | a(n) -> ((), n)\n  | b()  -> (s, s + 1)\nrule r =\n  /* why */\n  | n=X if f(n) && n > 1 \"x\" { n } | Y { 0 }\n"
        );
    }

    #[test]
    fn syntax_errors_are_reported() {
        assert!(format("grammar G\nrule e = | { 1\n", DEFAULT_WIDTH).is_err());
    }
}
