// ---------------- Functions on strings ----------------
// Only in parsers whose spec uses them. Positions count characters (code points).

function $strLen(s: string): bigint {
  let n = s.length;
  for (let i = 0; i < s.length; i++) if (s.codePointAt(i)! > 0xffff) n--, i++;
  return BigInt(n);
}

/** The characters from..to; negative positions count from the end, and those outside are the nearest ones inside. */
function $slice(s: string, from: bigint, to: bigint): string {
  const cs = Array.from(s);
  const place = (k: bigint) => (k < 0n ? Math.max(0, Number(k) + cs.length) : Number(k));
  return cs.slice(place(from), place(to)).join("");
}

function $replace(s: string, from: string, to: string): string {
  return from === "" ? s : s.split(from).join(to);
}

function $trimStart(s: string): string {
  return s.replace(/^[ \t-\r]+/, "");
}

function $trimEnd(s: string): string {
  let i = s.length;
  while (i > 0 && " \t\n\r\v\f".includes(s[i - 1]!)) i--;
  return s.slice(0, i);
}

function $trim(s: string): string {
  return $trimEnd($trimStart(s));
}

function $toLower(s: string): string {
  return s.replace(/[A-Z]+/g, (c) => c.toLowerCase());
}

function $toUpper(s: string): string {
  return s.replace(/[a-z]+/g, (c) => c.toUpperCase());
}

function $split(s: string, sep: string): readonly string[] {
  return sep === "" ? [s] : s.split(sep);
}

/** The value of an ASCII letter or digit as a digit, or 99. */
function $digit(c: string): number {
  return /^[0-9A-Za-z]$/.test(c) ? parseInt(c, 36) : 99;
}

function $intOfBase(s: string, base: bigint, loc: Loc): bigint {
  if (base < 2n || base > 36n) {
    throw new $ActionError($msg("parse_int: the base {0} is not between 2 and 36", String(base)), loc);
  }
  const from = s.startsWith("-") ? 1 : 0;
  let v = 0n;
  for (let i = from; i < s.length; i++) {
    const d = $digit(s[i]!);
    if (d >= Number(base)) throw new $ActionError($msg("parse_int: invalid integer {0}", $pyRepr(s)), loc);
    // (Once it is out of range it stays so)
    if (v <= $I64_MAX + 1n) v = v * base + BigInt(d);
  }
  if (s.length === from) throw new $ActionError($msg("parse_int: invalid integer {0}", $pyRepr(s)), loc);
  if (from > 0) v = -v;
  if (v < $I64_MIN || v > $I64_MAX) throw new $ActionError($msg("parse_int: integer out of range {0}", $pyRepr(s)), loc);
  return v;
}

/** [-+]?(0x)?H*(.H*)?(p[-+]?D+)? with a digit, to the nearest number. */
function $hexFloat(s: string, loc: Loc): number {
  const parts = /^([-+]?)(?:0[xX])?([0-9a-fA-F]*)(?:\.([0-9a-fA-F]*))?(?:[pP]([-+]?[0-9]+))?$/.exec(s);
  const digits = parts ? parts[2]! + (parts[3] ?? "") : "";
  if (!parts || digits === "") {
    throw new $ActionError($msg("parse_float: invalid float {0}", $pyRepr(s)), loc);
  }
  // The number is m * 2^e, and a bit more if `more`
  const first = digits.replace(/^0+/, "");
  const m = BigInt("0x0" + first.slice(0, 15));
  const more = /[^0]/.test(first.slice(15));
  let e = Math.max(-(2 ** 50), Math.min(Number(parts[4] ?? "0"), 2 ** 50));
  e += 4 * (Math.max(0, first.length - 15) - (parts[3] ?? "").length);
  const f = $scaled(m, e, more);
  return parts[1] === "-" ? -f : f;
}

/** The number nearest to m * 2^e (and a bit more if `more`, with m >= 2^56), to even if there are two. */
function $scaled(m: bigint, e: number, more: boolean): number {
  if (m === 0n) return 0;
  const bits = m.toString(2).length;
  const top = e + bits - 1;
  if (top > 1023) return Infinity;
  // The bits that a number of this size has
  const keep = top >= -1022 ? 53 : top + 1075;
  if (keep < 0) return 0;
  const drop = bits - keep;
  let q = drop > 0 ? m >> BigInt(drop) : m << BigInt(-drop);
  if (drop > 0) {
    const rest = m & ((1n << BigInt(drop)) - 1n);
    const half = 1n << BigInt(drop - 1);
    if (rest > half || (rest === half && (more || (q & 1n) === 1n))) q += 1n;
  }
  // (A carry goes into the exponent)
  const view = new DataView(new ArrayBuffer(8));
  view.setBigUint64(0, q + (BigInt(Math.max(0, top + 1022)) << 52n));
  return view.getFloat64(0);
}

const $ESCAPES: ReadonlyMap<string, string> = new Map([
  ["n", "\n"],
  ["t", "\t"],
  ["r", "\r"],
  ["0", "\0"],
  ["a", "\x07"],
  ["b", "\b"],
  ["f", "\f"],
  ["v", "\v"],
  ...["/", "\\", '"', "'", "`"].map((c): [string, string] => [c, c]),
]);

function $unescape(s: string, loc: Loc): string {
  const re =
    /\\(?:x([0-9a-fA-F]{2})|u\{([0-9a-fA-F]{1,6})\}|u([dD][89abAB][0-9a-fA-F]{2})\\u([dD][c-fC-F][0-9a-fA-F]{2})|u([0-9a-fA-F]{4})|([\ud800-\udbff][\udc00-\udfff]|[^]?))/g;
  return s.replace(re, (_all, x?: string, braces?: string, high?: string, low?: string, u?: string, name?: string) => {
    if (high !== undefined) return String.fromCharCode(parseInt(high, 16), parseInt(low!, 16));
    const hex = x ?? braces ?? u;
    if (hex === undefined) {
      const c = $ESCAPES.get(name!);
      if (c !== undefined) return c;
    } else {
      const c = parseInt(hex, 16);
      if (c <= 0x10ffff && !(c >= 0xd800 && c <= 0xdfff)) return String.fromCodePoint(c);
    }
    throw new $ActionError($msg("unescape: invalid escape {0}", $pyRepr("\\" + (name ?? (x === undefined ? "u" : "x")))), loc);
  });
}
