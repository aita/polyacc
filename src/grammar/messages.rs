//! Hand-written syntax error messages (like Menhir's `.messages` files).
//!
//! A `.messages` file holds entries separated by blank lines. An entry is one or more sentences,
//! then the message (one or more lines). A sentence is a start rule and the tokens of an input
//! whose last token causes the error:
//!
//! ```text
//! # comments start with `#`
//! prog: "lambda" IDENT ":" ";"
//! prog: "lambda" IDENT ":" ")"
//! A lambda needs a body after `:`.
//! ```
//!
//! Tokens are written as in the spec (`IDENT`, `"lambda"`), and `EOF` is the end of input. Each
//! sentence is run on the parse tables; the state where its last token is found to be an error gets
//! the message. A guarded terminal is written as `polyacc states` shows it, `IDENT (type_name)`: an
//! `IDENT` whose guard is true. Plain `IDENT` is one that no guard takes; the last token of a
//! sentence, being an error, is always plain. Sentences are stored rather than state numbers, which change with the grammar.

use super::classify::Step;
use super::lalr::{Action, Tables};
use super::{Grammar, Variants};
use std::collections::{BTreeMap, HashSet, VecDeque};

/// The message text `list-errors` writes, which marks an entry as not written yet
pub const PLACEHOLDER: &str = "<YOUR SYNTAX ERROR MESSAGE HERE>";

#[derive(Debug, Clone)]
pub struct Sentence {
    pub start: String,
    pub tokens: Vec<String>,
    /// 1-based line number
    pub line: usize,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub sentences: Vec<Sentence>,
    pub message: String,
}

/// A problem in a `.messages` file: (is an error, 1-based line, text)
pub type Problem = (bool, usize, String);

/// Split a sentence's tokens: names, and literals in double quotes (with the escapes that `list_errors`
/// writes, which are those of Rust), which are returned quoted the way the grammar shows them.
fn split_tokens(s: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut it = s.chars().peekable();
    while let Some(&c) = it.peek() {
        if c.is_whitespace() {
            it.next();
            continue;
        }
        if c == '"' {
            it.next();
            let mut lit = String::new();
            loop {
                match it.next() {
                    None => return Err("unclosed `\"`".into()),
                    Some('"') => break,
                    Some('\\') => match it.next() {
                        Some('n') => lit.push('\n'),
                        Some('t') => lit.push('\t'),
                        Some('r') => lit.push('\r'),
                        Some('0') => lit.push('\0'),
                        Some('u') if it.peek() == Some(&'{') => {
                            let hex: String = it.by_ref().skip(1).take_while(|&c| c != '}').collect();
                            lit.push(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or("wrong `\\u{...}`")?);
                        }
                        Some(e) => lit.push(e),
                        None => return Err("unclosed `\"`".into()),
                    },
                    Some(ch) => lit.push(ch),
                }
            }
            out.push(format!("{:?}", lit));
        } else if c == '(' && !out.is_empty() {
            // The name of a guarded terminal: `IDENT (type_name)`
            let mut w = String::from(" ");
            loop {
                match it.next() {
                    None => return Err("unclosed `(`".into()),
                    Some(ch) => {
                        w.push(ch);
                        if ch == ')' {
                            break;
                        }
                    }
                }
            }
            out.last_mut().unwrap().push_str(&w);
        } else {
            let mut w = String::new();
            while let Some(&ch) = it.peek() {
                if ch.is_whitespace() {
                    break;
                }
                w.push(ch);
                it.next();
            }
            out.push(w);
        }
    }
    Ok(out)
}

/// Whether the line is a sentence `start: ...`
fn sentence_line(l: &str) -> Option<(&str, &str)> {
    let (name, rest) = l.split_once(':')?;
    let ok = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_') && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    ok.then_some((name, rest))
}

pub fn parse(src: &str) -> (Vec<Entry>, Vec<Problem>) {
    let mut entries = Vec::new();
    let mut problems = Vec::new();
    let mut sentences: Vec<Sentence> = Vec::new();
    let mut message: Vec<&str> = Vec::new();
    let mut flush = |sentences: &mut Vec<Sentence>, message: &mut Vec<&str>, problems: &mut Vec<Problem>, line: usize| {
        if !sentences.is_empty() {
            if message.is_empty() {
                problems.push((true, sentences[0].line, "this entry has no message; write it on the lines after the sentences".into()));
            } else {
                entries.push(Entry { sentences: std::mem::take(sentences), message: message.join("\n") });
            }
        } else if !message.is_empty() {
            problems.push((true, line, "a message must follow a sentence such as `start: TOKEN TOKEN`".into()));
        }
        sentences.clear();
        message.clear();
    };
    let mut first_line = 1;
    // After a malformed sentence, the rest of its entry is skipped
    let mut broken = false;
    for (i, raw) in src.lines().enumerate() {
        let line = i + 1;
        let l = raw.trim_end();
        if l.trim_start().starts_with('#') {
            continue;
        }
        if l.trim().is_empty() {
            if broken {
                sentences.clear();
                message.clear();
                broken = false;
            }
            flush(&mut sentences, &mut message, &mut problems, first_line);
            first_line = line + 1;
            continue;
        }
        if broken {
            continue;
        }
        if message.is_empty() {
            if let Some((start, rest)) = sentence_line(l) {
                match split_tokens(rest) {
                    Ok(tokens) if !tokens.is_empty() => sentences.push(Sentence { start: start.to_string(), tokens, line }),
                    Ok(_) => {
                        problems.push((true, line, "a sentence needs at least one token: the one that causes the error".into()));
                        broken = true;
                    }
                    Err(e) => {
                        problems.push((true, line, e));
                        broken = true;
                    }
                }
                continue;
            }
        }
        message.push(l.trim());
    }
    if broken {
        sentences.clear();
        message.clear();
    }
    flush(&mut sentences, &mut message, &mut problems, first_line);
    (entries, problems)
}

/// What running a token sequence does
enum Outcome {
    /// The token at this index is an error in this state
    Error(usize, usize),
    /// All tokens taken without an error
    Taken,
    Accepted,
}

fn run(g: &Grammar, t: &Tables, start: usize, tokens: &[usize]) -> Outcome {
    let mut stack = vec![t.start_states[start]];
    for (i, &k) in tokens.iter().enumerate() {
        match feed(g, t, &mut stack, k) {
            Fed::Shifted => {}
            Fed::Error(s) => return Outcome::Error(i, s),
            Fed::Accepted => return Outcome::Accepted,
        }
    }
    Outcome::Taken
}

enum Fed {
    Shifted,
    Error(usize),
    Accepted,
}

/// Feed one terminal: reduce as the table says, then shift it (the LR runtimes do the same).
fn feed(g: &Grammar, t: &Tables, stack: &mut Vec<usize>, k: usize) -> Fed {
    loop {
        let s = *stack.last().unwrap();
        // As the runtimes do, a token that could be a guarded one is reduced on before it is known not to be
        let first = match t.steps[s].get(&k) {
            Some(Step::Reduce(p)) => Some(Action::Reduce(*p)),
            _ => None,
        };
        match t.action[s].get(&k).or(first.as_ref()) {
            None => return Fed::Error(s),
            Some(Action::Accept) => return Fed::Accepted,
            Some(Action::Shift(to)) => {
                stack.push(*to);
                return Fed::Shifted;
            }
            Some(Action::Reduce(p)) => {
                let pr = &g.prods[*p];
                stack.truncate(stack.len() - pr.rhs.len());
                let top = *stack.last().unwrap();
                stack.push(t.goto[top][&pr.lhs]);
            }
        }
    }
}

/// Map each entry's sentences to states, setting `messages` of every table. Returns the problems.
pub fn apply(g: &Grammar, v: &mut Variants, rule_names: &[String], entries: &[Entry]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let term = |name: &str| -> Option<usize> {
        if name == "EOF" {
            return Some(0);
        }
        (2..g.terminals.len()).find(|&i| g.terminals[i].name == name)
    };
    // (table, state) -> line of the sentence that set it
    let mut set_by: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for (_, t) in v.tables.iter_mut() {
        t.messages = vec![String::new(); t.states.len()];
    }
    for e in entries {
        if e.message == PLACEHOLDER {
            continue;
        }
        for s in &e.sentences {
            let Some(start) = g.starts.iter().position(|&(r, _)| rule_names[r] == s.start) else {
                problems.push((true, s.line, format!("`{}` is not a start rule", s.start)));
                continue;
            };
            let mut ks = Vec::new();
            for tok in &s.tokens {
                match term(tok) {
                    Some(k) => ks.push(k),
                    None => problems.push((true, s.line, format!("unknown token `{}`", tok))),
                }
            }
            if ks.len() != s.tokens.len() {
                continue;
            }
            if g.terminals[ks[ks.len() - 1]].guarded.is_some() {
                let base = g.terminals[ks[ks.len() - 1]].guarded.unwrap().0;
                problems.push((true, s.line, format!("the last token is an error, so it is not a guarded one: write `{}`", g.terminals[base].name)));
                continue;
            }
            if let Some(i) = ks[..ks.len() - 1].iter().position(|&k| k == 0) {
                problems.push((true, s.line, format!("`EOF` must be the last token (it is token {})", i + 1)));
                continue;
            }
            let mut matched = false;
            let mut outcome = String::new();
            let mut clash = None;
            for (ti, (rg, t)) in v.tables.iter_mut().enumerate() {
                match run(rg, t, start, &ks) {
                    Outcome::Error(i, st) if i == ks.len() - 1 => {
                        matched = true;
                        if let Some(&prev) = set_by.get(&(ti, st)) {
                            if t.messages[st] != e.message {
                                clash = Some(prev);
                            }
                            continue;
                        }
                        set_by.insert((ti, st), s.line);
                        t.messages[st] = e.message.clone();
                    }
                    Outcome::Error(i, _) => outcome = format!("token {} (`{}`) is already an error", i + 1, s.tokens[i]),
                    Outcome::Taken => outcome = "its last token is not an error".into(),
                    Outcome::Accepted => outcome = "the input is accepted".into(),
                }
            }
            if let Some(prev) = clash {
                problems.push((false, s.line, format!("this sentence ends in an error in the same state as the one on line {}, whose message is used", prev)));
            }
            if !matched {
                problems.push((false, s.line, format!("this sentence does not end in a syntax error: {}; the entry is ignored for it", outcome)));
            }
        }
    }
    problems
}

/// The first sentence (start symbol, terminals ending with the erroneous one) found for each state
/// in which a syntax error can be found: breadth-first over the stacks reached by shifting, one
/// per state on top.
fn error_sentences(g: &Grammar, t: &Tables) -> BTreeMap<usize, (usize, Vec<usize>)> {
    let mut found: BTreeMap<usize, (usize, Vec<usize>)> = BTreeMap::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut queue: VecDeque<(usize, Vec<usize>, Vec<usize>)> = VecDeque::new();
    for (k, &s) in t.start_states.iter().enumerate() {
        queue.push_back((k, vec![s], vec![]));
        seen.insert(s);
    }
    let terms: Vec<usize> = std::iter::once(0).chain(2..g.terminals.len()).collect();
    while let Some((k, stack, sentence)) = queue.pop_front() {
        for &tm in &terms {
            let mut st = stack.clone();
            match feed(g, t, &mut st, tm) {
                Fed::Error(_) if g.terminals[tm].guarded.is_some() => {}
                Fed::Error(s) => {
                    found.entry(s).or_insert_with(|| {
                        let mut w = sentence.clone();
                        w.push(tm);
                        (k, w)
                    });
                }
                Fed::Shifted => {
                    if seen.insert(*st.last().unwrap()) {
                        let mut w = sentence.clone();
                        w.push(tm);
                        queue.push_back((k, st, w));
                    }
                }
                Fed::Accepted => {}
            }
        }
    }
    found
}

/// A `.messages` template: an entry for each state of each table in which a syntax error can be
/// found, unless a sentence listed for an earlier table already ends there. `default(table, state)`
/// describes the message a state gets without one.
pub fn list_errors(v: &Variants, rule_names: &[String], default: &dyn Fn(usize, usize) -> String) -> String {
    let mut out = String::new();
    out.push_str("# Syntax error messages: one entry per state in which a syntax error can be found.\n");
    out.push_str("# An entry is one or more sentences `start: TOKENS`, whose last token causes the error,\n");
    out.push_str("# then its message. Entries whose message is left as below are ignored.\n");
    let mut listed: Vec<(usize, Vec<usize>)> = Vec::new();
    for (ti, (g, t)) in v.tables.iter().enumerate() {
        let mut covered: HashSet<usize> = HashSet::new();
        for (k, w) in &listed {
            if let Outcome::Error(i, s) = run(g, t, *k, w) {
                if i == w.len() - 1 {
                    covered.insert(s);
                }
            }
        }
        let name = |x: usize| if x == 0 { "EOF".to_string() } else { g.terminals[x].name.clone() };
        for (s, (k, w)) in error_sentences(g, t) {
            if covered.contains(&s) {
                continue;
            }
            out.push('\n');
            let toks: Vec<String> = w.iter().map(|&x| name(x)).collect();
            out.push_str(&format!("{}: {}\n", rule_names[g.starts[k].0], toks.join(" ")));
            let table = if v.tables.len() > 1 { format!("table {}, ", ti) } else { String::new() };
            // (A literal in the message may have a line break, which would end the comment)
            let message: String = default(ti, s).chars().flat_map(|c| if c.is_control() { c.escape_default().collect() } else { vec![c] }).collect();
            out.push_str(&format!("# {}state {}; by default: {}\n", table, s, message));
            out.push_str(PLACEHOLDER);
            out.push('\n');
            listed.push((k, w));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries() {
        let (es, ps) = parse("# c\nprog: \"a\" B\nprog: EOF\nfirst line\nsecond line\n\nprog: \"\\\"\"\nmsg\n");
        assert!(ps.is_empty(), "{:?}", ps);
        assert_eq!(es.len(), 2);
        assert_eq!(es[0].sentences.len(), 2);
        assert_eq!(es[0].sentences[0].tokens, vec!["\"a\"", "B"]);
        assert_eq!(es[0].message, "first line\nsecond line");
        assert_eq!(es[1].sentences[0].tokens, vec!["\"\\\"\""]);
        // Literals as `list_errors` writes them
        let lit = "a\n\r\t\0\u{1}\u{2028}\u{202e}\"\\é";
        assert_eq!(split_tokens(&format!("{:?} B", lit)), Ok(vec![format!("{:?}", lit), "B".to_string()]));
        let (_, ps) = parse("prog: A\n\nmsg\n");
        assert_eq!(ps.len(), 2);
    }
}
