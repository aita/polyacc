//! Expressions as text, for C and C++, whose operators are the same.

/// An expression, and how tightly it binds, so that parentheses are only where C or a reader needs
/// them (compilers warn about both too many and too few)
#[derive(Clone, Debug)]
pub struct E {
    pub s: String,
    pub p: u8,
}

pub const OR: u8 = 4;
pub const AND: u8 = 5;
pub const BITS: u8 = 6;
pub const EQ: u8 = 9;
pub const LESS: u8 = 10;
pub const SUM: u8 = 12;
pub const PRODUCT: u8 = 13;
pub const UNARY: u8 = 14;
pub const POSTFIX: u8 = 15;

pub fn e(s: impl Into<String>, p: u8) -> E {
    E { s: s.into(), p }
}

impl E {
    /// As an operand of something that binds as tightly as `p`
    pub fn at(&self, p: u8) -> String {
        if self.p >= p { self.s.clone() } else { format!("({})", self.s) }
    }
}

/// The label at the end of a block of `emit::flow`
pub fn label(k: usize) -> String {
    if k == 0 { "done".into() } else { format!("done_{}", k + 1) }
}

pub fn not(x: E) -> E {
    match x.s.strip_prefix('!') {
        Some(s) if x.p == UNARY => e(s, UNARY),
        _ => e(format!("!{}", x.at(UNARY)), UNARY),
    }
}

pub fn both(xs: Vec<E>) -> E {
    junction(xs, " && ", AND)
}

pub fn either(xs: Vec<E>) -> E {
    if xs.len() == 1 {
        return both(xs);
    }
    // (`a && b || c` is right, but compilers and readers want the parentheses)
    let xs = xs.into_iter().map(|x| if x.p == AND { e(format!("({})", x.s), POSTFIX) } else { x }).collect();
    junction(xs, " || ", OR)
}

pub fn junction(mut xs: Vec<E>, sign: &str, p: u8) -> E {
    match xs.len() {
        1 => xs.remove(0),
        _ => e(xs.iter().map(|x| x.at(p)).collect::<Vec<_>>().join(sign), p),
    }
}
