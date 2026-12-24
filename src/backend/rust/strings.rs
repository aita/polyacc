// ---------------- Functions on strings ----------------
// Only in parsers whose spec uses them. Positions count characters.

const TY_SPACE: [char; 6] = [' ', '\t', '\n', '\r', '\x0b', '\x0c'];

fn ty_str_len(s: &str) -> i64 {
    s.chars().count() as i64
}

/// The characters from..to; negative positions count from the end, and those outside are the nearest
/// ones inside
fn ty_slice(s: &str, from: i64, to: i64) -> &str {
    // The byte at character k, or at the end
    let at = |k: usize| s.char_indices().nth(k).map_or(s.len(), |(i, _)| i);
    let n = if from < 0 || to < 0 { ty_str_len(s) } else { 0 };
    let place = |k: i64| if k < 0 { k.saturating_add(n).max(0) } else { k } as usize;
    let (from, to) = (place(from), place(to));
    if from < to { &s[at(from)..at(to)] } else { "" }
}

fn ty_replace(s: &str, from: &str, to: &str) -> String {
    if from.is_empty() { s.to_string() } else { s.replace(from, to) }
}

fn ty_split<'a>(s: &'a str, sep: &str) -> Vec<&'a str> {
    if sep.is_empty() { vec![s] } else { s.split(sep).collect() }
}

fn ty_int_of_base(s: &str, base: i64, loc: Loc) -> TyResult<i64> {
    if !(2..=36).contains(&base) {
        return Err(ty_fail(&ty_msg("parse_int: the base {0} is not between 2 and 36", &[&base.to_string()]), loc));
    }
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(base as u32)) {
        return Err(ty_fail(&ty_msg("parse_int: invalid integer {0}", &[&ty_py_repr(s)]), loc));
    }
    i64::from_str_radix(s, base as u32).map_err(|_| ty_fail(&ty_msg("parse_int: integer out of range {0}", &[&ty_py_repr(s)]), loc))
}

/// `[-+]?(0x)?H*(.H*)?(p[-+]?D+)?` with a digit, to the nearest number
fn ty_hex_float(s: &str, loc: Loc) -> TyResult<f64> {
    let bad = || ty_fail(&ty_msg("parse_float: invalid float {0}", &[&ty_py_repr(s)]), loc);
    let t = s.strip_prefix(['+', '-']).unwrap_or(s);
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    let (digits, exp) = t.split_once(['p', 'P']).map_or((t, None), |(d, e)| (d, Some(e)));
    // The number is m * 2^e, and a bit more if `more`
    let (mut m, mut e, mut more, mut point, mut some) = (0u64, 0i64, false, false, false);
    for c in digits.chars() {
        if c == '.' && !point {
            point = true;
            continue;
        }
        let d = c.to_digit(16).ok_or_else(bad)? as u64;
        some = true;
        if m >> 58 == 0 {
            m = m << 4 | d;
            e -= if point { 4 } else { 0 };
        } else {
            more |= d != 0;
            e += if point { 0 } else { 4 };
        }
    }
    if let Some(x) = exp {
        let d = x.strip_prefix(['+', '-']).unwrap_or(x);
        if d.is_empty() || !d.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad());
        }
        let n = d.bytes().fold(0i64, |n, b| (n * 10 + (b - b'0') as i64).min(1 << 50));
        e += if x.starts_with('-') { -n } else { n };
    }
    if !some {
        return Err(bad());
    }
    let sign = if s.starts_with('-') { -1.0 } else { 1.0 };
    Ok(sign * ty_scaled(m, e, more))
}

/// The number nearest to m * 2^e (and a bit more if `more`, with m >= 2^58), to even if there are two
fn ty_scaled(m: u64, e: i64, more: bool) -> f64 {
    if m == 0 {
        return 0.0;
    }
    let bits = 64 - m.leading_zeros() as i64;
    let top = e + bits - 1;
    if top > 1023 {
        return f64::INFINITY;
    }
    // The bits that a number of this size has
    let keep = if top >= -1022 { 53 } else { top + 1075 };
    if keep < 0 {
        return 0.0;
    }
    let drop = bits - keep;
    let mut q = if drop > 0 { m >> drop } else { m << -drop };
    if drop > 0 {
        let (rest, half) = (m & ((1 << drop) - 1), 1 << (drop - 1));
        if rest > half || (rest == half && (more || q & 1 == 1)) {
            q += 1;
        }
    }
    // (A carry goes into the exponent)
    f64::from_bits(q + (((top + 1022).max(0) as u64) << 52))
}

fn ty_unescape(s: &str, loc: Loc) -> TyResult<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('\\') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let c = rest.chars().next();
        let bad = || ty_fail(&ty_msg("unescape: invalid escape {0}", &[&ty_py_repr(&format!("\\{}", c.map_or(String::new(), String::from)))]), loc);
        let c = c.ok_or_else(bad)?;
        rest = &rest[c.len_utf8()..];
        // The number of the next n hexadecimal digits
        let hex = |t: &str, n: usize| t.get(..n).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit())).and_then(|d| u32::from_str_radix(d, 16).ok());
        let (code, len) = match c {
            'n' => (10, 0),
            't' => (9, 0),
            'r' => (13, 0),
            '0' => (0, 0),
            'a' => (7, 0),
            'b' => (8, 0),
            'f' => (12, 0),
            'v' => (11, 0),
            '/' | '\\' | '"' | '\'' | '`' => (c as u32, 0),
            'x' => (hex(rest, 2).ok_or_else(bad)?, 2),
            'u' if rest.starts_with('{') => {
                let n = rest.find('}').filter(|n| (2..=7).contains(n)).ok_or_else(bad)?;
                (hex(&rest[1..], n - 1).ok_or_else(bad)?, n + 1)
            }
            'u' => {
                let h = hex(rest, 4).ok_or_else(bad)?;
                match rest[4..].strip_prefix("\\u").and_then(|t| hex(t, 4)) {
                    Some(l) if h >> 10 == 0x36 && l >> 10 == 0x37 => (0x10000 + ((h & 0x3FF) << 10) + (l & 0x3FF), 10),
                    _ => (h, 4),
                }
            }
            _ => return Err(bad()),
        };
        out.push(char::from_u32(code).ok_or_else(bad)?);
        rest = &rest[len..];
    }
    out.push_str(rest);
    Ok(out)
}
