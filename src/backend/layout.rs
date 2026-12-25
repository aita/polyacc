//! The layout of the parse and lexer tables that all backends (and `polypact run`, which includes the
//! Rust runtime) emit. It shares what the configurations of a spec have in common and decodes to
//! exactly the tables of `Variants`:
//!
//! - **Actions and gotos** are rows of cells packed by row displacement, all configurations in one
//!   array. A cell holds its *column* (and its code), and no two different rows have the same
//!   base, so `base[state] + column` finds the entry of the row iff the cell there holds the
//!   column. States with equal rows share the row by having the same base: sharing costs no load.
//! - The reduction a state has most often is replaced by `DEFAULT` in its row and kept per state
//!   (`act_default`), so the many states that differ only in the production they reduce share
//!   rows too. This is not a default reduction: a terminal without an action has no cell. But the
//!   states that only reduce come last (`reducing`), and there the parsing loops go by
//!   `act_default` before they read a token.
//! - What a state has besides its actions (kernel items, error messages) is a number in shared tables.
//! - The lexers of all configurations are merged into one minimal DFA with a start state for each.
//!
//! Numbers are stored in the narrowest of 8, 16 and 32 bits that holds the whole table (`Nums`);
//! cells have two fields of 16 bits, or of 32 when a column or code does not fit (`Cells`).
//!
//! C, C++ and Go get arrays, Rust and OCaml strings of bytes that are read in place. Java, TypeScript
//! and Python decode a compressed string (`Sections`) when a table is first used. Java and TypeScript
//! have the two fields of the cells as separate arrays; Python has the rows without the packing
//! (`Rows`), and makes a dict of a row when a parse first comes to a state that has it.

use super::python::deflate::{base64, zlib};
use super::{action_code, error_info};
use crate::elab::contexts::Step as Move;
use crate::elab::{Checked, Convert, LexTarget};
use crate::grammar::chains::{self, Folded};
use crate::grammar::classify::Step;
use crate::grammar::dialects::Dialects;
use crate::grammar::errors::Category;
use crate::grammar::lalr::Action;
use crate::grammar::{Grammar, Variants, FIRST_TOKEN};
use crate::lexgen::{merge, Dfa};
use std::collections::{BTreeMap, HashMap};

/// A table of unsigned numbers, `bits` (8, 16 or 32) wide.
#[derive(Clone, Debug, PartialEq)]
pub struct Nums {
    pub bits: u32,
    pub values: Vec<u64>,
}

impl Nums {
    /// The width that `max` needs
    fn width(max: u64) -> u32 {
        match max {
            0..=0xFF => 8,
            0x100..=0xFFFF => 16,
            _ => 32,
        }
    }

    /// One type for the tables of all configurations: the width the largest number needs
    fn all(tables: Vec<Vec<usize>>) -> Vec<Nums> {
        let bits = Self::width(tables.iter().flatten().max().copied().unwrap_or(0) as u64);
        tables.into_iter().map(|t| Nums { bits, values: t.into_iter().map(|x| x as u64).collect() }).collect()
    }

    fn new(values: Vec<usize>) -> Nums {
        Self::all(vec![values]).pop().unwrap()
    }

    /// The numbers as source text
    pub fn literals(&self) -> Vec<String> {
        self.values.iter().map(|x| x.to_string()).collect()
    }

    /// A table of its own, in the width it needs
    pub fn of(values: impl IntoIterator<Item = usize>) -> Nums {
        Self::new(values.into_iter().collect())
    }

    /// Little-endian bytes
    pub fn bytes(&self) -> Vec<u8> {
        self.values.iter().flat_map(|x| x.to_le_bytes().into_iter().take(self.bits as usize / 8)).collect()
    }
}

/// The code of a cell that stands for the state's most frequent reduction
const DEFAULT: i64 = i64::MIN;

/// Rows of cells packed by row displacement. A cell is `column | (code + bias) << bits`, where
/// `bias` is `1 << (bits - 1)`; the biased code 0 is `DEFAULT`; a free cell has all bits of the
/// column set.
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    /// Width of each of the two fields: 16 or 32
    pub bits: u32,
    pub cells: Vec<u64>,
}

type Row = Vec<(usize, i64)>;

impl Cells {
    /// Pack the rows (columns below `width`, ascending) by first fit, longest first. Returns the
    /// cells and the base of each row; every column of a row is within the cells.
    fn pack(rows: &[&Row], width: usize) -> (Cells, Vec<usize>) {
        let mut order: Vec<usize> = (0..rows.len()).collect();
        order.sort_by_key(|&r| std::cmp::Reverse(rows[r].len()));
        let mut base = vec![0; rows.len()];
        // Bases taken, by base
        let mut taken: Vec<bool> = Vec::new();
        let mut cells: Vec<Option<(usize, i64)>> = Vec::new();
        let mut first_free = 0usize;
        for r in order {
            let row = rows[r];
            let mut b = first_free.saturating_sub(row.first().map_or(0, |&(c, _)| c));
            // Also an empty row needs a base of its own: any cell might hold its column
            while taken.get(b) == Some(&true) || row.iter().any(|&(c, _)| matches!(cells.get(b + c), Some(Some(_)))) {
                b += 1;
            }
            if taken.len() <= b {
                taken.resize(b + 1, false);
            }
            taken[b] = true;
            base[r] = b;
            if cells.len() < b + width {
                cells.resize(b + width, None);
            }
            for &cell in row {
                cells[b + cell.0] = Some(cell);
            }
            while first_free < cells.len() && cells[first_free].is_some() {
                first_free += 1;
            }
        }
        let fits = |bits: u32| {
            let top = 1i64 << (bits - 1);
            width < (1 << bits) && cells.iter().flatten().all(|&(_, v)| v == DEFAULT || (-top < v && v < top))
        };
        let bits = if fits(16) { 16 } else { 32 };
        (Self::encode(&cells, bits), base)
    }

    fn encode(cells: &[Option<(usize, i64)>], bits: u32) -> Cells {
        let cells = cells
            .iter()
            .map(|c| match *c {
                None => (1 << bits) - 1,
                Some((c, DEFAULT)) => c as u64,
                Some((c, v)) => c as u64 | ((v + (1 << (bits - 1))) as u64) << bits,
            })
            .collect();
        Cells { bits, cells }
    }

    /// The column and code of cell `i`, if it is not free
    fn decode(&self, i: usize) -> Option<(usize, i64)> {
        let (col, code) = (self.cells[i] & ((1 << self.bits) - 1), (self.cells[i] >> self.bits) as i64);
        (col != (1 << self.bits) - 1).then(|| (col as usize, if code == 0 { DEFAULT } else { code - (1 << (self.bits - 1)) }))
    }

    /// The columns (below `width`) of the cells, for runtimes that have them in an array of their own.
    /// A free cell has all bits set, as here.
    pub fn columns(&self, width: usize) -> Nums {
        let bits = Nums::width(width as u64);
        Nums { bits, values: (0..self.cells.len()).map(|i| self.decode(i).map_or((1 << bits) - 1, |(c, _)| c as u64)).collect() }
    }

    /// The codes of the cells, `default` in place of `DEFAULT`; 0 in a free cell
    pub fn codes(&self, default: i64) -> Vec<i64> {
        (0..self.cells.len()).map(|i| self.decode(i).map_or(0, |(_, v)| if v == DEFAULT { default } else { v })).collect()
    }

    /// The rows without the packing: each once, in the order of the bases, and the numbers of the
    /// rows at `bases`
    fn rows(&self, width: usize, bases: Vec<&Nums>) -> (Rows, Vec<Nums>) {
        let mut distinct: Vec<u64> = bases.iter().flat_map(|b| b.values.iter().copied()).collect();
        distinct.sort_unstable();
        distinct.dedup();
        let mut r = Rows { default_ptr: vec![0], defaults: vec![], ptr: vec![0], columns: vec![], codes: vec![] };
        for &b in &distinct {
            for col in 0..width {
                match self.decode(b as usize + col) {
                    Some((c, DEFAULT)) if c == col => r.defaults.push(c),
                    Some((c, v)) if c == col => {
                        r.columns.push(c);
                        r.codes.push(v);
                    }
                    _ => {}
                }
            }
            r.default_ptr.push(r.defaults.len());
            r.ptr.push(r.columns.len());
        }
        let number = |b: &u64| distinct.binary_search(b).unwrap();
        (r, bases.iter().map(|t| Nums::of(t.values.iter().map(number))).collect())
    }

    /// The cells as source text (hexadecimal: a C literal that needs 64 bits is unsigned)
    pub fn literals(&self) -> Vec<String> {
        self.cells.iter().map(|x| format!("{:#x}", x)).collect()
    }

    /// Little-endian bytes
    pub fn bytes(&self) -> Vec<u8> {
        self.cells.iter().flat_map(|x| x.to_le_bytes().into_iter().take(self.bits as usize / 4)).collect()
    }
}

/// Rows of cells one after the other. Row `r` has the columns `defaults[default_ptr[r] .. default_ptr[r + 1]]`
/// with the code `DEFAULT`, and `columns[ptr[r] .. ptr[r + 1]]` with the codes beside them.
#[derive(Clone, Debug)]
pub struct Rows {
    pub default_ptr: Vec<usize>,
    pub defaults: Vec<usize>,
    pub ptr: Vec<usize>,
    pub columns: Vec<usize>,
    pub codes: Vec<i64>,
}

/// What a syntax error message needs to know about a state (see `grammar::errors::ErrorInfo`)
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ErrorRecord {
    /// Where its list of categories starts in `ParseLayout::cats`
    pub expects: usize,
    pub ctx: String,
    pub bracket: i64,
    /// If `bracket` > 0, where the category of what can be in the brackets starts in `ParseLayout::cats`
    pub inside: usize,
}

/// The parse tables of all configurations.
#[derive(Clone, Debug)]
pub struct ParseLayout {
    /// Codes: >= 0 shift, -1 accept, <= -2 reduce (production = -code - 2), or the default
    pub act: Cells,
    /// Codes: the state
    pub goto: Cells,
    /// Kernel items of the states: kernel `k` is (production, dot) pairs `kernel_off[k] .. kernel_off[k + 1]`
    pub kernel_off: Nums,
    /// The pairs, flat: production, dot, production, dot, ...
    pub kernel_items: Nums,
    pub errors: Vec<ErrorRecord>,
    /// The categories of the error messages. First each distinct category: the number of its name,
    /// the number of its terminals, and those. Then each distinct list of categories: its length,
    /// and where each of them starts.
    pub cats: Nums,
    pub cat_names: Vec<String>,
    /// In the order of `Variants::tables`
    pub configs: Vec<StateLayout>,
    /// How the parser decides the reading of a token (all empty without guarded terminals)
    pub classify: Classify,
    /// The folded reductions of the action rows, if the backend wants them (`parse_layout_as`)
    pub folded: Folded,
}

/// `grammar::classify` as tables. A token whose terminal `t` has hidden ones (`bases[t] > 0`) is
/// looked up at `rows[config][state * width + bases[t] - 1]`. If that is 0, the token is plain; else it
/// is where the step starts in `steps`: a 0 and the production of a reduction that comes first, or the
/// number of guards to try and, for each, twice its hidden terminal, plus 1 if the terminal must be shown to fit.
#[derive(Clone, Debug)]
pub struct Classify {
    /// The spec has effects or guards
    pub fx: bool,
    pub bases: Vec<usize>,
    /// The number of terminals that have hidden ones
    pub width: usize,
    pub rows: Vec<Nums>,
    pub steps: Nums,
    /// Each hidden terminal and the one of its token
    pub hidden: Vec<(usize, usize)>,
}

fn classify(c: &Checked, g: &Grammar, v: &Variants) -> Classify {
    let fx = c.has_effects();
    let hidden: Vec<(usize, usize)> = g.terminals.iter().enumerate().filter_map(|(h, t)| t.guarded.map(|(base, _)| (h, base))).collect();
    if hidden.is_empty() {
        return Classify { fx, bases: vec![], width: 0, rows: v.tables.iter().map(|_| Nums::of([])).collect(), steps: Nums::of([]), hidden };
    }
    let (mut bases, mut width) = (vec![0; g.terminals.len()], 0);
    for &(_, base) in &hidden {
        if bases[base] == 0 {
            width += 1;
            bases[base] = width;
        }
    }
    let mut steps = vec![0];
    let mut known: HashMap<Vec<usize>, usize> = HashMap::new();
    let mut rows = vec![];
    for (_, t) in &v.tables {
        let mut row = vec![0; t.steps.len() * width];
        for (s, of) in t.steps.iter().enumerate() {
            for (base, step) in of {
                let code = match step {
                    Step::Reduce(p) => vec![0, *p],
                    Step::Guards(tries) => [tries.len()].into_iter().chain(tries.iter().map(|y| 2 * y.terminal + usize::from(y.probe))).collect(),
                };
                row[s * width + bases[*base] - 1] = *known.entry(code).or_insert_with_key(|code| {
                    steps.extend(code);
                    steps.len() - code.len()
                });
            }
        }
        rows.push(row);
    }
    Classify { fx, bases, width, rows: Nums::all(rows), steps: Nums::new(steps), hidden }
}

/// The tables of one configuration, indexed by state. Each has the same width in all configurations.
#[derive(Clone, Debug)]
pub struct StateLayout {
    pub act_base: Nums,
    /// The production that a `DEFAULT` cell of the state's row reduces
    pub act_default: Nums,
    pub goto_base: Nums,
    /// Index of the state's kernel
    pub kernel: Nums,
    /// Index into `ParseLayout::errors`
    pub error: Nums,
    /// The states from this one on only reduce, by `act_default` (`Tables::reducing`)
    pub reducing: usize,
    /// After the states come copies with other folded reductions (`chains::Rows`), only in the bases and
    /// `act_default`: the state that each is of. They do not only reduce
    pub copies: Vec<usize>,
}

/// Numbers for distinct values, in the order they are first seen
struct Interner<T>(HashMap<T, usize>);

impl<T: std::hash::Hash + Eq> Interner<T> {
    fn new() -> Self {
        Interner(HashMap::new())
    }

    fn get(&mut self, x: T) -> usize {
        let n = self.0.len();
        *self.0.entry(x).or_insert(n)
    }

    fn values(&self) -> Vec<&T> {
        let mut v: Vec<(&T, usize)> = self.0.iter().map(|(x, &i)| (x, i)).collect();
        v.sort_by_key(|&(_, i)| i);
        v.into_iter().map(|(x, _)| x).collect()
    }
}

/// Take the most frequent reduction out of an action row: the row with `DEFAULT` in its place,
/// and its production (0 if the row has no reduction). If several stand for one production of the
/// grammar, that production counts first.
fn split_default(mut row: Row, original: impl Fn(usize) -> usize) -> (Row, usize) {
    let mut counts: BTreeMap<i64, usize> = BTreeMap::new();
    for &(_, code) in row.iter().filter(|&&(_, code)| code <= -2) {
        *counts.entry(code).or_default() += 1;
    }
    let mut all: BTreeMap<usize, usize> = BTreeMap::new();
    for (&code, n) in &counts {
        *all.entry(original((-code - 2) as usize)).or_default() += n;
    }
    let Some(&prod) = all.iter().rev().max_by_key(|&(_, n)| n).map(|(p, _)| p) else { return (row, 0) };
    let Some((&most, _)) = counts.iter().filter(|(&code, _)| original((-code - 2) as usize) == prod).max_by_key(|&(_, n)| n) else { return (row, 0) };
    for (_, code) in row.iter_mut().filter(|(_, code)| *code == most) {
        *code = DEFAULT;
    }
    (row, (-most - 2) as usize)
}

pub fn parse_layout(c: &Checked, g: &Grammar, v: &Variants) -> ParseLayout {
    parse_layout_as(c, g, v, None)
}

/// The layout with folded reductions, if `passes` says which productions only pass a value on (`chains::fold`)
pub fn parse_layout_as(c: &Checked, g: &Grammar, v: &Variants, passes: Option<&dyn Fn(usize) -> bool>) -> ParseLayout {
    let mut folded = Folded::default();
    let rows = v.tables.iter().map(|(rg, t)| match passes {
        Some(passes) => chains::fold(rg, t, passes, &mut folded),
        None => chains::Rows { action: t.action.clone(), goto: t.goto.clone(), copies: vec![] },
    });
    let mut rows: Vec<_> = rows.collect();
    let numbers = passes.map(|passes| folded.order(g, passes));
    let action_code = |a: &Action| match (a, &numbers) {
        (&Action::Reduce(p), Some(new)) => action_code(&Action::Reduce(new[p])),
        _ => action_code(a),
    };
    let (mut act_rows, mut goto_rows) = (Interner::<Row>::new(), Interner::<Row>::new());
    let (mut kernels, mut errors) = (Interner::<&[(usize, usize)]>::new(), Interner::<ErrorRecord>::new());
    let (mut categories, mut lists) = (Interner::<Category>::new(), Interner::<Vec<usize>>::new());
    let (mut act, mut default, mut goto, mut kernel, mut error) = (vec![], vec![], vec![], vec![], vec![]);
    for ((rg, t), rows) in v.tables.iter().zip(&rows) {
        let (a, d): (Vec<usize>, Vec<usize>) = rows
            .action
            .iter()
            .map(|row| {
                let (row, d) = split_default(row.iter().map(|(&k, a)| (k, action_code(a))).collect(), |p| folded.original(g, p));
                (act_rows.get(row), d)
            })
            .unzip();
        act.push(a);
        default.push(d);
        goto.push(rows.goto.iter().map(|row| goto_rows.get(row.iter().map(|(&n, &s)| (n, s as i64)).collect())).collect::<Vec<_>>());
        kernel.push(t.states.iter().map(|st| kernels.get(&st.kernel)).collect());
        let ei = error_info(c, rg, t);
        let numbers: Vec<usize> = ei.categories.iter().map(|x| categories.get(x.clone())).collect();
        // (`expects` is the number of the list, until all lists have a place)
        let records = (0..t.states.len()).map(|s| ErrorRecord {
            expects: lists.get(ei.expects[s].iter().map(|&x| numbers[x]).collect()),
            ctx: ei.ctx[s].clone(),
            bracket: ei.bracket[s],
            // (the number of the category, until all have a place)
            inside: if ei.bracket[s] > 0 && !ei.categories.is_empty() { numbers[ei.inside[s]] } else { 0 },
        });
        error.push(records.map(|r| errors.get(r)).collect());
    }
    let (act_cells, act_bases) = Cells::pack(&act_rows.values(), g.terminals.len());
    let (goto_cells, goto_bases) = Cells::pack(&goto_rows.values(), g.nonterms.len());
    let based = |rows: Vec<Vec<usize>>, bases: &[usize]| Nums::all(rows.iter().map(|t| t.iter().map(|&r| bases[r]).collect()).collect());
    let kernels = kernels.values();
    let mut off = vec![0];
    for k in &kernels {
        off.push(off[off.len() - 1] + k.len());
    }
    let mut states: Vec<StateLayout> = Vec::new();
    let (act, goto) = (based(act, &act_bases), based(goto, &goto_bases));
    for ((((act_base, act_default), goto_base), kernel), error) in act.into_iter().zip(Nums::all(default)).zip(goto).zip(Nums::all(kernel)).zip(Nums::all(error)) {
        let reducing = v.tables[states.len()].1.reducing;
        let copies = std::mem::take(&mut rows[states.len()].copies);
        states.push(StateLayout { act_base, act_default, goto_base, kernel, error, reducing, copies });
    }
    let mut cat_names = Interner::<&str>::new();
    let mut cats: Vec<usize> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    for x in categories.values() {
        starts.push(cats.len());
        cats.extend([cat_names.get(&x.name), x.terminals.len()]);
        cats.extend(&x.terminals);
    }
    let mut list_starts: Vec<usize> = Vec::new();
    for x in lists.values() {
        list_starts.push(cats.len());
        cats.push(x.len());
        cats.extend(x.iter().map(|&i| starts[i]));
    }
    ParseLayout {
        act: act_cells,
        goto: goto_cells,
        kernel_off: Nums::new(off),
        kernel_items: Nums::new(kernels.iter().flat_map(|k| k.iter().flat_map(|&(p, d)| [p, d])).collect()),
        errors: errors.values().into_iter().map(|e| ErrorRecord { expects: list_starts[e.expects], inside: if e.bracket > 0 { starts.get(e.inside).copied().unwrap_or(0) } else { 0 }, ..e.clone() }).collect(),
        cats: Nums::new(cats),
        cat_names: cat_names.values().into_iter().map(|x| x.to_string()).collect(),
        configs: states,
        classify: classify(c, g, v),
        folded,
    }
}

impl ParseLayout {
    /// Each kernel's (production, dot) pairs
    pub fn kernels(&self) -> Vec<Vec<(usize, usize)>> {
        let items: Vec<(usize, usize)> = self.kernel_items.values.chunks(2).map(|x| (x[0] as usize, x[1] as usize)).collect();
        self.kernel_off.values.windows(2).map(|k| items[k[0] as usize..k[1] as usize].to_vec()).collect()
    }

    /// The action rows and, for each configuration, the row of each state (instead of `act_base`)
    pub fn act_rows(&self, g: &Grammar) -> (Rows, Vec<Nums>) {
        self.act.rows(g.terminals.len(), self.configs.iter().map(|s| &s.act_base).collect())
    }

    /// The goto rows, likewise. They have no `DEFAULT`.
    pub fn goto_rows(&self, g: &Grammar) -> (Rows, Vec<Nums>) {
        self.goto.rows(g.nonterms.len(), self.configs.iter().map(|s| &s.goto_base).collect())
    }

    /// The kernels and the error records, which all configurations share: the tables `kernel_off` and
    /// `kernel_items`, then an array for each field of the records, `expects`, `ctx` (as numbers that
    /// `intern` gives the strings), `bracket` and `inside`, and then `cats` and `cat_names` (as such numbers)
    pub fn record_sections(&self, out: &mut Sections, mut intern: impl FnMut(&str) -> usize) {
        out.nums(&self.kernel_off);
        out.nums(&self.kernel_items);
        out.nums(&Nums::of(self.errors.iter().map(|e| e.expects)));
        out.nums(&Nums::of(self.errors.iter().map(|e| intern(&e.ctx))));
        out.signed(self.errors.iter().map(|e| e.bracket));
        out.nums(&Nums::of(self.errors.iter().map(|e| e.inside)));
        out.nums(&self.cats);
        out.nums(&Nums::of(self.cat_names.iter().map(|x| intern(x))));
    }

    /// Every number in 32 bits, every cell in 2 x 32: the format of tables that do not fit in less
    pub fn widen(&mut self) {
        for x in [&mut self.act, &mut self.goto] {
            let cells: Vec<_> = (0..x.cells.len()).map(|i| x.decode(i)).collect();
            *x = Cells::encode(&cells, 32);
        }
        self.kernel_off.bits = 32;
        self.kernel_items.bits = 32;
        self.cats.bits = 32;
        for x in self.classify.rows.iter_mut().chain([&mut self.classify.steps]) {
            x.bits = 32;
        }
        for s in &mut self.configs {
            for x in [&mut s.act_base, &mut s.act_default, &mut s.goto_base, &mut s.kernel, &mut s.error] {
                x.bits = 32;
            }
        }
    }
}

/// The bytes of the narrowest signed type that holds all of `xs`
pub fn signed_size(xs: &[i64]) -> usize {
    [1, 2, 4].into_iter().find(|n| xs.iter().all(|x| x >> (8 * n - 1) == x >> 63)).expect("table entry out of range")
}

/// Tables one after the other as bytes, for the runtimes that decode them. A table is 32 bits,
/// `length << 3 | signed << 2 | log2(bytes of a number)`, then its numbers, padded to a multiple of 4
/// bytes. Everything is little-endian.
#[derive(Default)]
pub struct Sections {
    out: Vec<u8>,
    /// The least number of bytes of a number
    min_size: usize,
}

impl Sections {
    /// Without single bytes, for Java, where they are signed
    pub fn without_bytes() -> Sections {
        Sections { min_size: 2, ..Sections::default() }
    }

    fn table(&mut self, len: usize, kind: u32, data: impl IntoIterator<Item = u8>) {
        let head = u32::try_from(len).ok().filter(|n| n >> 29 == 0).expect("table too long") << 3 | kind;
        self.out.extend(head.to_le_bytes());
        self.out.extend(data);
        self.out.resize(self.out.len().next_multiple_of(4), 0);
    }

    pub fn nums(&mut self, n: &Nums) {
        let size = (n.bits as usize / 8).max(self.min_size);
        self.table(n.values.len(), size.ilog2(), n.values.iter().flat_map(|x| x.to_le_bytes().into_iter().take(size)));
    }

    /// Numbers in the narrowest signed type
    pub fn signed(&mut self, xs: impl IntoIterator<Item = i64>) {
        let xs: Vec<i64> = xs.into_iter().collect();
        let size = signed_size(&xs).max(self.min_size);
        self.table(xs.len(), 4 | (size as u32).ilog2(), xs.iter().flat_map(|x| x.to_le_bytes().into_iter().take(size)));
    }

    pub fn bytes(&self) -> &[u8] {
        &self.out
    }

    /// base64 of the zlib-compressed bytes
    pub fn base64(&self) -> String {
        base64(&zlib(&self.out))
    }
}

/// The numbers of `Dialects`, as the runtimes read them: `holds` by condition and configuration, the conditions
/// of the productions and where these are, those of the terminals, pairs of a state of the lexer and the
/// condition of the skip it accepts, and the configurations to try, as many for each
pub fn dialect_nums(d: &Dialects, lex: &LexLayout) -> [Nums; 6] {
    debug_assert!(d.tries.iter().all(|t| t.len() == d.tries[0].len()));
    [
        Nums::of(d.conditions.iter().flat_map(|w| w.holds.iter().map(|&h| h as usize))),
        Nums::of(d.prod_when.iter().copied()),
        Nums::of(d.prod_live.iter().copied()),
        Nums::of(d.term_when.iter().copied()),
        Nums::of(lex.skips.iter().flat_map(|&(s, w)| [s, w])),
        Nums::of(d.tries.iter().flatten().copied()),
    ]
}

/// The lexers of all configurations, as one DFA. State 0 is the dead state.
#[derive(Clone, Debug)]
pub struct LexLayout {
    /// Byte -> class
    pub class: Nums,
    pub num_classes: usize,
    /// `trans[state * num_classes + class]`: the next state
    pub trans: Nums,
    /// State -> 0: not accepting, 1: skip, else the terminal (`FIRST_TOKEN` is 2), a kept skip (its
    /// kind), or from `special_from` on what `special` says
    pub accept: Nums,
    /// The start state of each lexer, in the order of `Checked::lexers`
    pub starts: Vec<usize>,
    /// With contexts: the start states of each lexer by context (0: it does not exist there)
    pub context_starts: Vec<Vec<usize>>,
    /// What messages call the contexts ("" for `main`)
    pub context_names: Vec<String>,
    pub special_from: usize,
    pub special: Vec<Special>,
    /// The states that accept a skip with `#[when]`, with its condition (a number of
    /// `Dialects::conditions`), if the parser tries other dialects
    pub skips: Vec<(usize, usize)>,
}

/// A code of `LexLayout::accept` for a text that does more than give its token
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Special {
    /// The terminal or kept skip, or 1
    pub kind: usize,
    /// What the conversion function gets: `kind`, or the code itself if the token has another
    /// conversion here (`conversions`)
    pub convert: usize,
    /// 0: nothing, 1: leave the context, 2 + c: enter the context c
    pub step: usize,
}

/// The codes of the declarations `Checked::lex`, the first special one, and the special ones
fn lex_codes(c: &Checked) -> (Vec<usize>, usize, Vec<Special>) {
    let kinds = FIRST_TOKEN + c.tokens.len();
    let from = kinds + c.kept.len();
    let mut special: Vec<Special> = Vec::new();
    // The conversion of each, None for that of the token
    let mut own: Vec<Option<Convert>> = Vec::new();
    let codes = c.lex.iter().map(|d| {
        let (kind, convert) = match d.target {
            LexTarget::Token(k) => (k + FIRST_TOKEN, d.convert.filter(|_| d.convert != c.tokens[k].convert)),
            LexTarget::Skip(None) => (1, None),
            LexTarget::Skip(Some(k)) => (kinds + k, None),
        };
        let step = match d.step {
            Move::Stay => 0,
            Move::Leave => 1,
            Move::Enter(x) => x + 2,
        };
        if step == 0 && convert.is_none() {
            return kind;
        }
        let same = (0..special.len()).find(|&i| special[i].kind == kind && special[i].step == step && own[i] == convert);
        from + same.unwrap_or_else(|| {
            special.push(Special { kind, convert: if convert.is_some() { from + special.len() } else { kind }, step });
            own.push(convert);
            special.len() - 1
        })
    });
    (codes.collect(), from, special)
}

/// The conversions of the texts of tokens to their values: the code that `convert` gets (a terminal,
/// or a special code), the token, and the conversion
pub fn conversions(c: &Checked) -> Vec<(usize, usize, Convert)> {
    let mut out: Vec<(usize, usize, Convert)> = c.tokens.iter().enumerate().filter_map(|(k, t)| Some((k + FIRST_TOKEN, k, t.convert?))).collect();
    let (codes, from, special) = lex_codes(c);
    for (i, s) in special.iter().enumerate().filter(|(i, s)| s.convert == from + i) {
        let d = codes.iter().position(|&x| x == from + i).unwrap();
        out.push((from + i, s.kind - FIRST_TOKEN, c.lex[d].convert.unwrap()));
    }
    out
}

pub fn lex_layout(c: &Checked, dialects: Option<&Dialects>) -> LexLayout {
    const { assert!(FIRST_TOKEN == 2) };
    // Accept terminals instead of patterns, so that the lexers can share states
    let (codes, special_from, special) = lex_codes(c);
    // With the conditions of skips, as multiples of this
    let whens = special_from + special.len();
    let dfas: Vec<Dfa> = c
        .lexers
        .iter()
        .map(|l| {
            let when = |p: usize| dialects.map_or(0, |x| x.skip_when[l.decls[p]]);
            let accept = l.dfa.accept.iter().map(|a| a.map(|p| codes[l.decls[p]] + when(p) * whens));
            Dfa { accept: accept.collect(), ..l.dfa.clone() }
        })
        .collect();
    // Each start state of each lexer
    let roots: Vec<(usize, usize, usize)> = c.lexers.iter().enumerate().flat_map(|(i, l)| l.starts.iter().enumerate().filter_map(move |(x, s)| Some((i, x, (*s)?)))).collect();
    let (d, at) = merge(&dfas, &roots.iter().map(|&(i, _, s)| (i, s)).collect::<Vec<_>>());
    let mut context_starts = vec![vec![0; c.contexts.len()]; c.lexers.len()];
    for (&(i, x, _), s) in roots.iter().zip(at) {
        context_starts[i][x] = s + 1;
    }
    // (All codes are less than `whens`)
    let skips = d.accept.iter().enumerate().filter_map(|(s, a)| Some((s + 1, (*a)? / whens)).filter(|x| x.1 > 0)).collect();
    let mut trans = vec![0; d.num_classes];
    trans.extend(d.trans.iter().flatten().map(|t| t.map_or(0, |t| t as usize + 1)));
    LexLayout {
        class: Nums::new(d.byte_class.iter().map(|&x| x as usize).collect()),
        num_classes: d.num_classes,
        trans: Nums::new(trans),
        accept: Nums::new(std::iter::once(0).chain(d.accept.iter().map(|a| a.map_or(0, |a| a % whens))).collect()),
        starts: context_starts.iter().map(|s| s[0]).collect(),
        context_starts,
        context_names: c.contexts.iter().enumerate().map(|(k, x)| if k == 0 { String::new() } else { x.show() }).collect(),
        special_from,
        special,
        skips,
    }
}

impl LexLayout {
    /// The tables `class`, `trans` and `accept`
    pub fn sections(&self, out: &mut Sections) {
        for t in [&self.class, &self.trans, &self.accept] {
            out.nums(t);
        }
    }

    pub fn widen(&mut self) {
        for x in [&mut self.class, &mut self.trans, &mut self.accept] {
            x.bits = 32;
        }
    }
}

/// The names the runtimes use for the number types of the tables, and their widths in bits
pub fn number_types(p: &ParseLayout, l: Option<&LexLayout>) -> Vec<(&'static str, u32)> {
    let s = &p.configs[0];
    // The runtimes contain the lexer even if the spec has none
    let lex = |f: fn(&LexLayout) -> &Nums| l.map_or(8, |l| f(l).bits);
    let mut out = vec![
        ("TyActCell", 2 * p.act.bits),
        ("TyGotoCell", 2 * p.goto.bits),
        ("TyActBase", s.act_base.bits),
        ("TyActDefault", s.act_default.bits),
        ("TyGotoBase", s.goto_base.bits),
        ("TyStateKernel", s.kernel.bits),
        ("TyStateError", s.error.bits),
        ("TyKernelOff", p.kernel_off.bits),
        ("TyKernelItem", p.kernel_items.bits),
        ("TyCat", p.cats.bits),
        ("TyLexClass", lex(|l| &l.class)),
        ("TyLexTrans", lex(|l| &l.trans)),
        ("TyLexAccept", lex(|l| &l.accept)),
    ];
    if p.classify.fx {
        out.extend([("TyReadRow", p.classify.rows[0].bits), ("TyReadStep", p.classify.steps.bits)]);
    }
    out
}

/// The tables as C and C++ source, which are the same but for string literals.
pub struct CTables {
    pub parse: ParseLayout,
    pub lex: Option<LexLayout>,
}

/// A C array: (element type, name, elements)
pub type CArray = (String, String, Vec<String>);

impl CTables {
    pub fn new(c: &Checked, g: &Grammar, v: &Variants, d: Option<&Dialects>) -> CTables {
        CTables { parse: parse_layout(c, g, v), lex: (!c.lexers.is_empty()).then(|| lex_layout(c, d)) }
    }

    /// The number types of the tables, which the runtime uses
    pub fn types(&self) -> Vec<String> {
        let mut out: Vec<String> = number_types(&self.parse, self.lex.as_ref()).iter().map(|(name, bits)| format!("typedef uint{}_t {};", bits, name)).collect();
        out.push(format!("enum {{ TY_ACT_BITS = {}, TY_GOTO_BITS = {} }};", self.parse.act.bits, self.parse.goto.bits));
        out
    }

    /// The arrays all configurations share
    pub fn shared_arrays(&self, str_lit: &dyn Fn(&str) -> String) -> Vec<CArray> {
        let p = &self.parse;
        let errors = p.errors.iter().map(|e| format!("{{{}, {}, {}, {}}}", e.expects, str_lit(&e.ctx), e.bracket, e.inside));
        vec![
            ("TyActCell".into(), "ty_act_cells".into(), p.act.literals()),
            ("TyGotoCell".into(), "ty_goto_cells".into(), p.goto.literals()),
            ("TyKernelOff".into(), "ty_kernel_off".into(), p.kernel_off.literals()),
            ("TyKernelItem".into(), "ty_kernel_items".into(), p.kernel_items.literals()),
            ("TyErrInfo".into(), "ty_errors".into(), errors.collect()),
            ("TyCat".into(), "ty_cats".into(), p.cats.literals()),
            ("char *const".into(), "ty_cat_names".into(), p.cat_names.iter().map(|x| str_lit(x)).collect()),
        ]
    }

    /// The arrays of configuration `i`, in the order of the fields of `TyParseTables`
    pub fn state_arrays(&self, i: usize, suffix: &str) -> Vec<CArray> {
        let s = &self.parse.configs[i];
        [
            ("TyActBase", "ty_act_base", &s.act_base),
            ("TyActDefault", "ty_act_default", &s.act_default),
            ("TyGotoBase", "ty_goto_base", &s.goto_base),
            ("TyStateKernel", "ty_state_kernel", &s.kernel),
            ("TyStateError", "ty_state_error", &s.error),
        ]
        .into_iter()
        .map(|(ty, name, t)| (ty.to_string(), format!("{}{}", name, suffix), t.literals()))
        .collect()
    }

    /// The arrays of the lexer, in the order of the fields of `TyLexTables`
    pub fn lex_arrays(&self) -> Vec<CArray> {
        let Some(l) = &self.lex else { return vec![] };
        [("TyLexClass", "ty_byte_class", &l.class), ("TyLexTrans", "ty_trans", &l.trans), ("TyLexAccept", "ty_accept", &l.accept)]
            .into_iter()
            .map(|(ty, name, t)| (ty.to_string(), name.to_string(), t.literals()))
            .collect()
    }
}
