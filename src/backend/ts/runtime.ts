// ---------------------------------------------------------------------------
// polypact runtime (TypeScript). Generated code; do not edit.
// Internal names start with `$`, which Pact identifiers cannot contain.
// ---------------------------------------------------------------------------

/** A source position. `offset` is a UTF-8 byte offset; `line` / `col` are 1-based (`col` counts characters). */
export class Pos {
  readonly offset: number;
  readonly line: number;
  readonly col: number;

  constructor(offset: number, line: number, col: number) {
    this.offset = offset;
    this.line = line;
    this.col = col;
  }

  toString(): string {
    return `${this.line}:${this.col}`;
  }
}

/** A half-open range [start, end). */
export class Loc {
  readonly start: Pos;
  readonly end: Pos;

  constructor(start: Pos, end: Pos) {
    this.start = start;
    this.end = end;
  }

  toString(): string {
    return `${this.start}-${this.end}`;
  }
}

/** The position of the first character. */
export const START_POS: Pos = new Pos(0, 1, 1);
/** The empty location at the start of the input. */
export const NO_LOC: Loc = new Loc(START_POS, START_POS);

/** The value of `()`. */
export type Unit = undefined;

/** `Some(x)` of an option whose value may itself be `null` (`Option<Option<T>>`); other options are `T | null`. */
export interface Some<T> {
  readonly some: T;
}

/**
 * One lexical, syntax, or semantic-action error. Also the value of the `error` symbol in actions
 * (the spec type `SyntaxError`). `found` is the display name of the offending token ("" for action errors).
 */
export interface SyntaxErrorInfo {
  readonly tag: "SyntaxError";
  readonly loc: Loc;
  readonly message: string;
  readonly expected: readonly string[];
  readonly found: string;
}

function $syntaxError(loc: Loc, message: string, expected: readonly string[], found: string): SyntaxErrorInfo {
  return { tag: "SyntaxError", loc, message, expected, found };
}

/** Thrown by the non-recovering entry points at the first error. `message` is `"line:col: text"`; `info.message` is the text. */
export class ParseError extends Error {
  readonly info: SyntaxErrorInfo;

  constructor(info: SyntaxErrorInfo) {
    super(`${info.loc.start}: ${info.message}`);
    this.name = "ParseError";
    this.info = info;
  }

  get loc(): Loc {
    return this.info.loc;
  }

  get expected(): readonly string[] {
    return this.info.expected;
  }

  get found(): string {
    return this.info.found;
  }
}

/** Thrown by extern implementations to report an error at the rule being reduced (or at the token, for a token conversion). */
export class ActionError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ActionError";
  }
}

/** An error raised by an action, located (not an Error: it never escapes the runtime). */
class $ActionError {
  readonly message: string;
  readonly loc: Loc;

  constructor(message: string, loc: Loc) {
    this.message = message;
    this.loc = loc;
  }
}

function $fail(message: string, loc: Loc): never {
  throw new $ActionError(message, loc);
}

/** Calls of generated `match` code that no arm matched (exhaustiveness makes this impossible). */
function $unreachable(): never {
  throw new Error("polypact: unreachable");
}

/** The level of a report of a `#[check]` function. */
export type Level = "none" | "warning" | "error";

/** A `diagnostic` declaration: its code (null if it has none) and its name in kebab-case (`duplicate-case`). */
export interface DiagnosticInfo {
  readonly code: string | null;
  readonly name: string;
}

/**
 * What a `#[check]` function reported (`error(d, msg, loc: l)`): the level (never "none"), the
 * diagnostic if one was given (else null), the message and where.
 */
export interface Report<D = unknown> {
  readonly level: Level;
  readonly diagnostic: D | null;
  readonly message: string;
  readonly loc: Loc;
}

/** The collector of the reports of a check function. `levelOf` gives the level a diagnostic is overridden to, or null. */
class $Reporter {
  readonly levelOf: ((d: unknown) => Level | null) | null;
  readonly out: Report[] = [];

  constructor(levelOf: ((d: unknown) => Level | null) | null) {
    this.levelOf = levelOf;
  }

  /** The level of a report of d at `level`: the override, if any ("none": dropped). */
  level(level: Level, d: unknown): Level {
    if (d !== null && this.levelOf !== null) {
      return this.levelOf(d) ?? level;
    }
    return level;
  }

  /** Record a report at the level `level()` gave (the message is built only then). */
  add(level: Level, d: unknown, message: string, loc: Loc): Unit {
    this.out.push({ level, diagnostic: d, message, loc });
    return undefined;
  }
}

/** Result of a recovering parse. */
export interface ParseResult<T, D = unknown> {
  /** The value; null when recovery failed (`accepted` is then false). */
  readonly value: T | null;
  /** Every reported error, in input order. */
  readonly errors: readonly SyntaxErrorInfo[];
  readonly accepted: boolean;
  /** What the start rule's `#[check]` function reported, in order (empty without one). */
  readonly diagnostics: readonly Report<D>[];
  /** Accepted without any error or error-level report. */
  readonly ok: boolean;
}

function $result<T, D>(value: T | null, errors: readonly SyntaxErrorInfo[], accepted: boolean, diagnostics: readonly Report<D>[]): ParseResult<T, D> {
  const ok = accepted && errors.length === 0 && diagnostics.every((r) => r.level !== "error");
  return { value, errors, accepted, diagnostics, ok };
}

type $CheckFn<T> = (r: $Reporter, v: T) => void;

/** The reports of the check function f on v; an error raised in f (`fail`) is the last. */
function $runCheck<T, D>(f: $CheckFn<T>, v: T, levelOf: ((d: unknown) => Level | null) | null): readonly Report<D>[] {
  const r = new $Reporter(levelOf);
  try {
    f(r, v);
  } catch (e) {
    if (e instanceof $ActionError) {
      r.out.push({ level: "error", diagnostic: null, message: e.message, loc: e.loc });
    } else if (e instanceof ActionError) {
      r.out.push({ level: "error", diagnostic: null, message: e.message, loc: NO_LOC });
    } else {
      throw e;
    }
  }
  return r.out as Report<D>[];
}

/** `#[check(f)]` on a non-recovering parse: the first error-level report fails it. */
function $check<T>(f: $CheckFn<T>, v: T, levelOf: ((d: unknown) => Level | null) | null): T {
  for (const r of $runCheck(f, v, levelOf)) {
    if (r.level === "error") {
      throw new ParseError($syntaxError(r.loc, r.message, [], ""));
    }
  }
  return v;
}

/** `#[check(f)]` on a recovering parse: its reports. */
function $checkResult<T, D>(f: $CheckFn<T>, res: ParseResult<T, D>, levelOf: ((d: unknown) => Level | null) | null): ParseResult<T, D> {
  // On an accepted parse, even when the value is null (an option start rule's None)
  if (!res.accepted) {
    return res;
  }
  return $result(res.value, res.errors, res.accepted, $runCheck<T, D>(f, res.value as T, levelOf));
}

// ---------------- Persistent maps ----------------

/** A change kept by an older version of a map: the key, its value there (or absent), and the next newer version. */
interface $MapDiff<K, V> {
  readonly key: K;
  readonly has: boolean;
  readonly value: V | undefined;
  readonly next: PersistentMap<K, V>;
}

/**
 * Persistent map (`Map<K, V>` in the spec): `set` and `remove` return a new map and leave this one
 * unchanged. The versions of a map share one JS Map: the newest holds it, and each older one holds
 * the change that turns it back into that version. Using an older version moves the table back to it
 * (rerooting, Baker's trick), so the usual use, where only the newest version is used, costs one
 * table operation. Keys are bigint, string or boolean (enum values are strings).
 */
export class PersistentMap<K, V> {
  $d: Map<K, V> | $MapDiff<K, V>;

  constructor() {
    this.$d = new Map<K, V>();
  }

  $root(): Map<K, V> {
    const d = this.$d;
    if (d instanceof Map) return d;
    const path: PersistentMap<K, V>[] = [];
    let m: PersistentMap<K, V> = this;
    for (;;) {
      const x = m.$d;
      if (x instanceof Map) break;
      path.push(m);
      m = x.next;
    }
    const t = m.$d as Map<K, V>;
    for (let i = path.length - 1; i >= 0; i--) {
      const v = path[i]!;
      const diff = v.$d as $MapDiff<K, V>;
      const has = t.has(diff.key);
      const cur = t.get(diff.key);
      if (diff.has) t.set(diff.key, diff.value as V);
      else t.delete(diff.key);
      diff.next.$d = { key: diff.key, has, value: cur, next: v };
      v.$d = t;
    }
    return t;
  }

  /** Whether the map has the key. */
  has(k: K): boolean {
    return this.$root().has(k);
  }

  /** The value of the key, or undefined. Use `has` when values may be undefined (`Map<K, ()>`). */
  get(k: K): V | undefined {
    return this.$root().get(k);
  }

  $with(k: K, has: boolean, v: V | undefined): PersistentMap<K, V> {
    const t = this.$root();
    const oldHas = t.has(k);
    const old = t.get(k);
    if (has) t.set(k, v as V);
    else t.delete(k);
    const n = new PersistentMap<K, V>();
    n.$d = t;
    this.$d = { key: k, has: oldHas, value: old, next: n };
    return n;
  }

  /** This map with k bound to v. */
  set(k: K, v: V): PersistentMap<K, V> {
    return this.$with(k, true, v);
  }

  /** This map without k. */
  remove(k: K): PersistentMap<K, V> {
    return this.has(k) ? this.$with(k, false, undefined) : this;
  }

  get size(): number {
    return this.$root().size;
  }

  /** The entries, in the order `cmp` gives their keys (the generated code passes the key type's order). */
  entries(cmp: (a: K, b: K) => number = $cmpKey as (a: K, b: K) => number): [K, V][] {
    return [...this.$root().entries()].sort((a, b) => cmp(a[0], b[0]));
  }
}

/** `map_get`: the value, or null. For a map of options the value is wrapped (`{ some: v }`). */
function $mapGet<K, V>(m: PersistentMap<K, V>, k: K): V | null {
  const t = m.$root();
  return t.has(k) ? (t.get(k) as V) : null;
}

function $mapGetW<K, V>(m: PersistentMap<K, V>, k: K): Some<V> | null {
  const t = m.$root();
  return t.has(k) ? { some: t.get(k) as V } : null;
}

/** Strings in code point order, which is the byte order of their UTF-8 (JS's `<` compares UTF-16 units). */
function $cmpStr(a: string, b: string): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const x = a.charCodeAt(i);
    const y = b.charCodeAt(i);
    if (x !== y) {
      // A surrogate (a code point above U+FFFF) sorts after every other unit
      const sx = x >= 0xd800 && x <= 0xdfff;
      const sy = y >= 0xd800 && y <= 0xdfff;
      if (sx !== sy) return sx ? 1 : -1;
      return x - y;
    }
  }
  return a.length - b.length;
}

function $cmpInt(a: bigint, b: bigint): number {
  return a < b ? -1 : a > b ? 1 : 0;
}

function $cmpBool(a: boolean, b: boolean): number {
  return Number(a) - Number(b);
}

/** Key order when the key type is not known (`toSexp`): enum values are strings to it */
function $cmpKey(a: unknown, b: unknown): number {
  if (typeof a === "bigint" && typeof b === "bigint") return $cmpInt(a, b);
  if (typeof a === "boolean" && typeof b === "boolean") return $cmpBool(a, b);
  return $cmpStr(String(a), String(b));
}

function $sexpMap<K, V>(m: PersistentMap<K, V>, cmp: (a: K, b: K) => number, fk: (k: K) => string, fv: (v: V) => string): string {
  return "(" + ["Map", ...m.entries(cmp).map(([k, v]) => "(" + fk(k) + " " + fv(v) + ")")].join(" ") + ")";
}

// ---------------- Built-in functions ----------------

/** x as a 64-bit two's complement integer (the integer built-ins wrap around). */
function $i64(x: bigint): bigint {
  return BigInt.asIntN(64, x);
}

// `/` truncates and `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a
// shift count outside 0..63 are errors (reported at `loc`).
function $intDiv(a: bigint, b: bigint, loc: Loc): bigint {
  if (b === 0n) return $fail("division by zero", loc);
  if (b === -1n && a === -0x8000000000000000n) return $fail("integer overflow in division", loc);
  return a / b;
}

function $intRem(a: bigint, b: bigint, loc: Loc): bigint {
  if (b === 0n) return $fail("division by zero", loc);
  return a % b;
}

function $intShl(a: bigint, b: bigint, loc: Loc): bigint {
  if (!(0n <= b && b < 64n)) return $fail(`shift count out of range: ${b}`, loc);
  return BigInt.asIntN(64, a << b);
}

function $intShr(a: bigint, b: bigint, loc: Loc): bigint {
  if (!(0n <= b && b < 64n)) return $fail(`shift count out of range: ${b}`, loc);
  return a >> b;
}

/**
 * A linked list of `n` elements. The lists that the user of the parser cannot get are such lists:
 * prepending an element and taking the rest are what `fn`s do with lists, and arrays need a copy
 * for both.
 */
interface $List<T> {
  readonly n: number;
  readonly head: T;
  readonly tail: $List<T>;
}

/** The empty list, the only one with `n === 0`; its other fields are never read. */
const $nil: $List<never> = { n: 0, head: undefined as never, tail: undefined as never };

function $cons<T>(head: T, tail: $List<T>): $List<T> {
  return { n: tail.n + 1, head, tail };
}

/** The elements of `a`, in front of those of `rest`. */
function $list<T>(a: readonly T[], rest: $List<T> = $nil): $List<T> {
  let r = rest;
  for (let i = a.length - 1; i >= 0; i--) r = $cons(a[i] as T, r);
  return r;
}

function $toArray<T>(xs: $List<T>): T[] {
  const a: T[] = [];
  for (let l = xs; l.n > 0; l = l.tail) a.push(l.head);
  return a;
}

function $append<T>(a: $List<T>, b: $List<T>): $List<T> {
  return b.n === 0 ? a : $list($toArray(a), b);
}

function $reverse<T>(xs: $List<T>): $List<T> {
  let r: $List<T> = $nil;
  for (let l = xs; l.n > 0; l = l.tail) r = $cons(l.head, r);
  return r;
}

function $sameStart(a: Loc, b: Loc): boolean {
  return a.start.offset === b.start.offset && a.start.line === b.start.line && a.start.col === b.start.col;
}

function $charCode(s: string): bigint {
  const c = s.codePointAt(0);
  return c === undefined ? -1n : BigInt(c);
}

function $charOf(n: bigint): string {
  return 0n <= n && n <= 0x10ffffn && !(0xd800n <= n && n <= 0xdfffn) ? String.fromCodePoint(Number(n)) : "\ufffd";
}

function $chars(s: string): readonly string[] {
  return Array.from(s);
}

/** Quote a string like Python's repr() does for printable text (only ASCII control characters are escaped). */
function $pyRepr(s: string): string {
  const q = s.includes("'") && !s.includes('"') ? '"' : "'";
  let out = q;
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    if (ch === "\\") {
      out += "\\\\";
    } else if (ch === q) {
      out += "\\" + ch;
    } else if (ch === "\n") {
      out += "\\n";
    } else if (ch === "\t") {
      out += "\\t";
    } else if (ch === "\r") {
      out += "\\r";
    } else if (c < 0x20 || c === 0x7f) {
      out += "\\x" + c.toString(16).padStart(2, "0");
    } else {
      out += ch;
    }
  }
  return out + q;
}

const $INT_RE = /^-?[0-9]+$/;
const $FLOAT_RE = /^[-+]?([0-9]+(\.[0-9]*)?|\.[0-9]+)([eE][-+]?[0-9]+)?$/;
const $I64_MIN = -(2n ** 63n);
const $I64_MAX = 2n ** 63n - 1n;

function $intOfString(s: string, loc: Loc): bigint {
  if (!$INT_RE.test(s)) {
    throw new $ActionError(`parse_int: invalid integer ${$pyRepr(s)}`, loc);
  }
  const v = BigInt(s);
  if (v < $I64_MIN || v > $I64_MAX) {
    throw new $ActionError(`parse_int: integer out of range ${$pyRepr(s)}`, loc);
  }
  return v;
}

function $floatOfString(s: string, loc: Loc): number {
  if (!$FLOAT_RE.test(s)) {
    throw new $ActionError(`parse_float: invalid float ${$pyRepr(s)}`, loc);
  }
  return Number(s);
}

/** Location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol. */
function $rangeLoc(locs: readonly Loc[], lo: number, hi: number, loc: Loc): Loc {
  if (lo < hi) {
    return new Loc(locs[lo]!.start, locs[hi - 1]!.end);
  }
  const p = lo > 0 ? locs[lo - 1]!.end : loc.start;
  return new Loc(p, p);
}

// ---------------- UTF-8 ----------------

/** The UTF-8 encoding of a string (a lone surrogate becomes U+FFFD). */
function $utf8(s: string): Uint8Array {
  const n = s.length;
  const out = new Uint8Array(n * 3);
  let j = 0;
  for (let i = 0; i < n; i++) {
    let c = s.charCodeAt(i);
    if (c < 0x80) {
      out[j++] = c;
      continue;
    }
    if (c >= 0xd800 && c <= 0xdfff) {
      const d = i + 1 < n ? s.charCodeAt(i + 1) : 0;
      if (c <= 0xdbff && d >= 0xdc00 && d <= 0xdfff) {
        c = 0x10000 + ((c - 0xd800) << 10) + (d - 0xdc00);
        i++;
        out[j++] = 0xf0 | (c >> 18);
        out[j++] = 0x80 | ((c >> 12) & 0x3f);
        out[j++] = 0x80 | ((c >> 6) & 0x3f);
        out[j++] = 0x80 | (c & 0x3f);
        continue;
      }
      c = 0xfffd;
    }
    if (c < 0x800) {
      out[j++] = 0xc0 | (c >> 6);
      out[j++] = 0x80 | (c & 0x3f);
    } else {
      out[j++] = 0xe0 | (c >> 12);
      out[j++] = 0x80 | ((c >> 6) & 0x3f);
      out[j++] = 0x80 | (c & 0x3f);
    }
  }
  return out.subarray(0, j);
}

/**
 * The code point at d[i] and the length of its encoding; an invalid sequence gives U+FFFD over its
 * maximal subpart (at least one byte), as Python's and the WHATWG decoders do.
 */
function $utf8At(d: Uint8Array, i: number, end: number): [number, number] {
  const b = d[i]!;
  if (b < 0x80) {
    return [b, 1];
  }
  let need: number;
  let cp: number;
  let lo = 0x80;
  let hi = 0xbf;
  if (b >= 0xc2 && b <= 0xdf) {
    need = 1;
    cp = b & 0x1f;
  } else if (b >= 0xe0 && b <= 0xef) {
    need = 2;
    cp = b & 0x0f;
    if (b === 0xe0) lo = 0xa0;
    if (b === 0xed) hi = 0x9f;
  } else if (b >= 0xf0 && b <= 0xf4) {
    need = 3;
    cp = b & 0x07;
    if (b === 0xf0) lo = 0x90;
    if (b === 0xf4) hi = 0x8f;
  } else {
    return [0xfffd, 1];
  }
  let k = 1;
  for (; k <= need; k++) {
    if (i + k >= end) {
      return [0xfffd, k];
    }
    const c = d[i + k]!;
    if (c < lo || c > hi) {
      return [0xfffd, k];
    }
    lo = 0x80;
    hi = 0xbf;
    cp = (cp << 6) | (c & 0x3f);
  }
  return [cp, k];
}

/** Decode d[start:end] as UTF-8, replacing invalid sequences with U+FFFD. */
function $decode(d: Uint8Array, start: number, end: number): string {
  let out = "";
  let i = start;
  while (i < end) {
    const b = d[i]!;
    if (b < 0x80) {
      let j = i + 1;
      while (j < end && d[j]! < 0x80) j++;
      out += String.fromCharCode(...d.subarray(i, j));
      i = j;
      continue;
    }
    const [cp, n] = $utf8At(d, i, end);
    out += String.fromCodePoint(cp);
    i += n;
  }
  return out;
}

// ---------------- Compressed tables ----------------

const $B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/** The bytes of base64 text in lines of a multiple of 4 characters. */
function $base64(s: string): Uint8Array {
  const val = new Uint8Array(128);
  for (let i = 0; i < 64; i++) val[$B64.charCodeAt(i)] = i;
  const out = new Uint8Array(((s.length * 3) >> 2) + 3);
  let j = 0;
  for (let i = 0; i < s.length; ) {
    if (s.charCodeAt(i) === 10) {
      i++;
      continue;
    }
    const w = (val[s.charCodeAt(i)]! << 18) | (val[s.charCodeAt(i + 1)]! << 12) | (val[s.charCodeAt(i + 2)]! << 6) | val[s.charCodeAt(i + 3)]!;
    i += 4;
    out[j++] = w >> 16;
    out[j++] = w >> 8;
    out[j++] = w;
  }
  return out.subarray(0, j);
}

/** zlib (RFC 1950 / 1951) decompression, to `size` bytes, of one block with the fixed Huffman code, which is what polypact writes. */
function $inflate(z: Uint8Array, size: number): Uint8Array {
  const out = new Uint8Array(size);
  const LEN_BASE = [3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131, 163, 195, 227, 258];
  const LEN_EXTRA = [0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0];
  const DIST_BASE = [1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577];
  const DIST_EXTRA = [0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13, 13];
  // Literal / length symbols by the next 9 bits: symbol << 4 | bits of its code. The first bit read is
  // the lowest here and the highest of a code.
  const syms = new Uint16Array(512);
  const rev = (c: number, k: number): number => {
    let r = 0;
    for (let i = 0; i < k; i++) r |= ((c >> i) & 1) << (k - 1 - i);
    return r;
  };
  for (let i = 0; i < 512; i++) {
    const c = rev(i, 9);
    if (c < 0x60) syms[i] = ((256 + (c >> 2)) << 4) | 7;
    else if (c < 0x180) syms[i] = (((c >> 1) - 0x30) << 4) | 8;
    else if (c < 0x190) syms[i] = ((280 + (c >> 1) - 0xc0) << 4) | 8;
    else syms[i] = ((144 + c - 0x190) << 4) | 9;
  }
  const dists = Array.from({ length: 32 }, (_, i) => rev(i, 5));
  let pos = 2; // after the zlib header
  let hold = 0;
  let bits = 0;
  if ((z[pos]! & 7) !== 3) throw new Error("polypact: unsupported compressed table");
  hold = z[pos++]! >> 3;
  bits = 5;
  for (let n = 0; ; ) {
    for (; bits < 24; bits += 8) hold |= z[pos++]! << bits;
    const e = syms[hold & 511]!;
    const sym = e >> 4;
    hold >>>= e & 15;
    bits -= e & 15;
    if (sym < 256) {
      out[n++] = sym;
      continue;
    }
    if (sym === 256) return out;
    const lx = LEN_EXTRA[sym - 257]!;
    const len = LEN_BASE[sym - 257]! + (hold & ((1 << lx) - 1));
    hold >>>= lx;
    bits -= lx;
    for (; bits < 24; bits += 8) hold |= z[pos++]! << bits;
    const d = dists[hold & 31]!;
    const dx = DIST_EXTRA[d]!;
    const dist = DIST_BASE[d]! + ((hold >> 5) & ((1 << dx) - 1));
    hold >>>= 5 + dx;
    bits -= 5 + dx;
    for (const end = n + len; n < end; n++) out[n] = out[n - dist]!;
  }
}

type $Nums = Uint8Array | Uint16Array | Uint32Array | Int8Array | Int16Array | Int32Array;

/** Reads tables one after the other: base64 of zlib-compressed bytes, `size` of them (see `Sections` in polypact's backend/layout.rs). */
class $Reader {
  readonly b: Uint8Array;
  readonly swap: boolean;
  at: number = 0;

  constructor(s: string, size: number) {
    this.b = $inflate($base64(s), size);
    this.swap = new Uint8Array(new Uint16Array([1]).buffer)[0] === 0;
  }

  /** The next table: 32 bits, `length << 3 | signed << 2 | log2(bytes of a number)`, and its numbers in multiples of 4 bytes. */
  nums(): $Nums {
    const b = this.b;
    const at = this.at + 4;
    const head = (b[at - 4]! | (b[at - 3]! << 8) | (b[at - 2]! << 16) | (b[at - 1]! << 24)) >>> 0;
    const n = head >>> 3;
    const size = 1 << (head & 3);
    this.at = at + ((n * size + 3) & ~3);
    if (this.swap) {
      for (let i = at; i < at + n * size; i += size) b.subarray(i, i + size).reverse();
    }
    switch (head & 7) {
      case 0:
        return new Uint8Array(b.buffer, at, n);
      case 1:
        return new Uint16Array(b.buffer, at, n);
      case 2:
        return new Uint32Array(b.buffer, at, n);
      case 4:
        return new Int8Array(b.buffer, at, n);
      case 5:
        return new Int16Array(b.buffer, at, n);
      default:
        return new Int32Array(b.buffer, at, n);
    }
  }

  /** The next table, of indexes into strs. */
  strs(strs: readonly string[]): string[] {
    return Array.from(this.nums(), (k) => strs[k]!);
  }
}

// ---------------- Lexing ----------------

/** A token. `value` is the token's value (the SyntaxErrorInfo for an ERROR token). */
export interface Token {
  readonly kind: number;
  readonly value: unknown;
  readonly loc: Loc;
  readonly text: string;
}

type $Converter = (s: string, loc: Loc, x: unknown) => unknown;

interface $LexTables {
  // Next state by state * 256 + byte (0: none). The lexers of all configurations have these in common.
  readonly rows: Uint16Array | Int32Array;
  // 0: not accepting, 1: skip, else the terminal
  readonly accept: $Nums;
  readonly start: number;
  readonly convert: readonly ($Converter | undefined)[];
}

/** The lexers of all configurations, which differ in the start state: the class of each byte, the transitions by class, the accept codes. */
function $loadLexers(r: $Reader, starts: readonly number[], convert: { readonly [k: number]: $Converter }): $LexTables[] {
  const cls = r.nums();
  const trans = r.nums();
  const accept = r.nums();
  const states = accept.length;
  const classes = trans.length / states;
  const rows = states <= 0x10000 ? new Uint16Array(states * 256) : new Int32Array(states * 256);
  for (let s = 0; s < states; s++) {
    for (let b = 0; b < 256; b++) {
      rows[s * 256 + b] = trans[s * classes + cls[b]!]!;
    }
  }
  const conv: ($Converter | undefined)[] = [];
  for (const k of Object.keys(convert)) {
    conv[Number(k)] = convert[Number(k)];
  }
  return starts.map((start) => ({ rows, accept, start, convert: conv }));
}

function $advance(data: Uint8Array, pos: Pos, n: number): Pos {
  let line = pos.line;
  let col = pos.col;
  const end = pos.offset + n;
  for (let i = pos.offset; i < end; i++) {
    const b = data[i]!;
    if (b === 10) {
      line++;
      col = 1;
    } else if ((b & 0xc0) !== 0x80) {
      col++;
    }
  }
  return new Pos(end, line, col);
}

/** What lexing remembers. Matching the longest token may look far ahead for nothing: a comment that is never
 * closed is known to be none only at the end of the input. So that the next one does not do the same again,
 * what such a scan came through (every $FAR bytes, a position and state after which no token ended) is
 * remembered, and a scan that comes there stops. So lexing is linear (Reps, "Maximal-munch tokenization in
 * linear time"). */
interface $Far {
  /** The states by position / $FAR (missing: nothing yet) */
  states: Map<number, number[]>;
  /** Up to where */
  end: number;
}

const $FAR = 32;

/** The longest match from start on, as in $lex: its length (-1: none) and accept code. Uses and extends what is
 * remembered. */
function $matchFar(far: $Far, t: $LexTables, data: Uint8Array, start: number): [number, number] {
  const n = data.length;
  let state = t.start;
  let i = start;
  let last = start;
  let lastState = state;
  let acc = 0;
  while (i < n) {
    state = t.rows[state * 256 + data[i]!]!;
    if (state === 0) break;
    i++;
    const a = t.accept[state]!;
    if (a !== 0) {
      last = i;
      lastState = state;
      acc = a;
    } else if (i % $FAR === 0 && i < far.end && far.states.get(i / $FAR)?.includes(state)) {
      break;
    }
  }
  if (i - last > 2 * $FAR) {
    state = lastState;
    for (let j = last; j + 1 < i; ) {
      state = t.rows[state * 256 + data[j++]!]!;
      if (j % $FAR === 0) {
        const s = far.states.get(j / $FAR);
        if (s === undefined) far.states.set(j / $FAR, [state]);
        else s.push(state);
      }
    }
    far.end = Math.max(far.end, i);
  }
  return [last > start ? last - start : -1, acc];
}

/** The tokens of text. The last token is EOF. */
function $lex(t: $LexTables, text: string, x: unknown): Token[] {
  const data = $utf8(text);
  const n = data.length;
  const ascii = n === text.length;
  const rows = t.rows;
  const accept = t.accept;
  const out: Token[] = [];
  const far: $Far = { states: new Map(), end: 0 };
  let pos = START_POS;
  while (pos.offset < n) {
    const start = pos.offset;
    let state = t.start;
    let i = start;
    let lastLen = -1;
    let lastAcc = 0;
    // (There only $matchFar scans)
    if (start < far.end) i = n + 3 * $FAR;
    while (i < n) {
      state = rows[state * 256 + data[i]!]!;
      if (state === 0) break;
      i++;
      const a = accept[state]!;
      if (a !== 0) {
        lastLen = i - start;
        lastAcc = a;
      }
    }
    if (i - start - lastLen > 2 * $FAR) [lastLen, lastAcc] = $matchFar(far, t, data, start);
    if (lastLen < 0) {
      // Lexical error: skip one character and hand an error token to the parser
      const [cp, w] = $utf8At(data, start, n);
      const ch = String.fromCodePoint(cp);
      const end = $advance(data, pos, w);
      const loc = new Loc(pos, end);
      const info = $syntaxError(loc, `unexpected character ${$pyRepr(ch)}`, [], $pyRepr(ch));
      out.push({ kind: 1, value: info, loc, text: $decode(data, start, end.offset) });
      pos = end;
      continue;
    }
    const end = $advance(data, pos, lastLen);
    if (lastAcc > 1) {
      const lexeme = ascii ? text.slice(start, end.offset) : $decode(data, start, end.offset);
      const loc = new Loc(pos, end);
      const conv = t.convert[lastAcc];
      let value: unknown = null;
      if (conv !== undefined) {
        try {
          value = conv(lexeme, loc, x);
        } catch (e) {
          let err: $ActionError;
          if (e instanceof $ActionError) {
            err = e;
          } else if (e instanceof ActionError) {
            err = new $ActionError(e.message, loc);
          } else {
            throw e;
          }
          out.push({ kind: 1, value: $syntaxError(err.loc, err.message, [], $pyRepr(lexeme)), loc, text: lexeme });
          pos = end;
          continue;
        }
      }
      out.push({ kind: lastAcc, value, loc, text: lexeme });
    }
    pos = end;
  }
  out.push({ kind: 0, value: null, loc: new Loc(pos, pos), text: "" });
  return out;
}

/** The token as the tables know it: one of a kind that they do not have is an error, as if the lexer had found it. */
function $known(t: $Tables, tok: Token): Token {
  const kind = tok.kind;
  if (kind >>> 0 === kind && kind < t.nTerms) return tok;
  return { kind: 1, value: $syntaxError(tok.loc, `unknown token kind ${kind}`, [], $pyRepr(tok.text)), loc: tok.loc, text: tok.text };
}

/** A source of tokens: an iterator that must end with EOF (kind 0). */
function $source(t: $Tables, tokens: Iterable<Token>): () => Token {
  if (Array.isArray(tokens)) {
    const a = tokens as readonly Token[];
    let i = 0;
    return () => {
      const tok = a[i++];
      if (tok === undefined) throw new Error("polypact: the tokens must end with EOF (kind 0)");
      return $known(t, tok);
    };
  }
  const it = tokens[Symbol.iterator]();
  return () => {
    const r = it.next();
    if (r.done) throw new Error("polypact: the tokens must end with EOF (kind 0)");
    return $known(t, r.value);
  };
}

// ---------------- Parsing (checkpoint style) ----------------

type $ActionFn = (v: readonly unknown[], l: readonly Loc[], loc: Loc, x: unknown) => unknown;

/** A production: left-hand side, right-hand side length, action. */
type $Prod = readonly [number, number, $ActionFn];

/** Shared by every configuration: the productions and the names of the symbols. */
interface $Shared {
  readonly prods: readonly $Prod[];
  readonly termNames: readonly string[];
  readonly ntNames: readonly string[];
  readonly prodLhs: readonly string[];
  readonly prodRhs: readonly (readonly string[])[];
  readonly prefer: readonly boolean[];
  // #[repair] (empty unless declared): for each terminal, -1 if a repair never inserts it, -2 if it is
  // inserted without a value, else the production computing its value (#[missing]); and the
  // nonterminals a repair may insert, with the production computing their value
  readonly repairTerms: readonly number[];
  readonly repairNts: readonly (readonly [number, number])[];
  // The rows of the action and goto tables, packed by row displacement: the entry of column c in the
  // row at b is in codes[b + c] if cols[b + c] === c.
  // Actions: >= 0 shift target, -1 accept, <= -2 reduce (production = -code - 2); the production one
  // past the last stands for actDefault of the state.
  readonly actCols: $Nums;
  readonly actCodes: $Nums;
  readonly gotoCols: $Nums;
  readonly gotoCodes: $Nums;
  // Kernel items: (production, dot) pairs of kernel k at kernelPtr[k] * 2 .. kernelPtr[k + 1] * 2
  readonly kernelPtr: $Nums;
  readonly items: $Nums;
  // Records for syntax error messages (see $syntaxErrorOf): where the list of the categories that a
  // state expects starts in cats, what was just read, +close / -close for bracket states
  readonly errExpects: $Nums;
  readonly errCtx: readonly string[];
  readonly errBracket: $Nums;
  // Categories: the number of the name in catNames, the number of terminals, the terminals. A list
  // of them: its length, then where each starts in cats
  readonly cats: $Nums;
  readonly catNames: readonly string[];
}

interface $Tables extends $Shared {
  readonly nTerms: number;
  // Of each state: where its rows are, its most frequent reduction, its kernel, its error record
  readonly actBase: $Nums;
  readonly actDefault: $Nums;
  // The states from this one on only reduce, by actDefault, so the parser does it before it reads the
  // next token
  readonly reducing: number;
  readonly gotoBase: $Nums;
  readonly stateKernel: $Nums;
  readonly stateError: $Nums;
  // GLR (empty unless #[glr]): actions besides the one in the table, by state * nTerms + terminal
  readonly extra: ReadonlyMap<number, readonly number[]>;
}

/** No action. */
const $NONE = -0x80000000;

function $act(t: $Tables, s: number, k: number): number {
  const i = t.actBase[s]! + k;
  if (t.actCols[i] !== k) return $NONE;
  const code = t.actCodes[i]!;
  return -code - 2 === t.prods.length ? -t.actDefault[s]! - 2 : code;
}

/** The goto of state s on nonterminal n, or -1. */
function $goto(t: $Tables, s: number, n: number): number {
  const i = t.gotoBase[s]! + n;
  return t.gotoCols[i] === n ? t.gotoCodes[i]! : -1;
}

/** The symbol state s is entered on (for Env.top / Env.stack). */
function $symbol(t: $Tables, s: number): string {
  const k = t.stateKernel[s]!;
  for (let i = t.kernelPtr[k]!; i < t.kernelPtr[k + 1]!; i++) {
    const dot = t.items[2 * i + 1]!;
    if (dot > 0) return t.prodRhs[t.items[2 * i]!]![dot - 1]!;
  }
  return "";
}

function $loadShared(r: $Reader, strs: readonly string[], fns: readonly $ActionFn[], repairTerms: readonly number[], repairNts: readonly (readonly [number, number])[]): $Shared {
  const lhs = r.nums();
  const lens = r.nums();
  const prefer = Array.from(r.nums(), (b) => b !== 0);
  const prods = fns.map((f, p): $Prod => [lhs[p]!, lens[p]!, f]);
  const termNames = r.strs(strs);
  const ntNames = r.strs(strs);
  const prodLhs = r.strs(strs);
  const rhs = r.strs(strs);
  let at = 0;
  const prodRhs = Array.from(lens, (n) => rhs.slice(at, (at += n)));
  return {
    prods, termNames, ntNames, prodLhs, prodRhs, prefer, repairTerms, repairNts,
    actCols: r.nums(), actCodes: r.nums(), gotoCols: r.nums(), gotoCodes: r.nums(),
    kernelPtr: r.nums(), items: r.nums(),
    errExpects: r.nums(), errCtx: r.strs(strs), errBracket: r.nums(), cats: r.nums(), catNames: r.strs(strs),
  };
}

/** The tables of a configuration. */
function $loadTables(r: $Reader, reducing: number, sh: $Shared): $Tables {
  const nTerms = sh.termNames.length;
  const states = { actBase: r.nums(), actDefault: r.nums(), gotoBase: r.nums(), stateKernel: r.nums(), stateError: r.nums() };
  // Groups of a state, a terminal, the number of codes and the codes
  const more = r.nums();
  const extra = new Map<number, readonly number[]>();
  for (let i = 0; i < more.length; i += 3 + more[i + 2]!) {
    extra.set(more[i]! * nTerms + more[i + 1]!, Array.from(more.subarray(i + 3, i + 3 + more[i + 2]!)));
  }
  return { ...sh, ...states, reducing, nTerms, extra };
}

class $Frame {
  readonly state: number;
  readonly value: unknown;
  readonly loc: Loc;
  readonly below: $Frame | null;

  constructor(state: number, value: unknown, loc: Loc, below: $Frame | null) {
    this.state = state;
    this.value = value;
    this.loc = loc;
    this.below = below;
  }
}

/** Number of tokens that must be shifted after an error before a new error is reported (as in yacc). */
const $ERR_SHIFTS = 3;

/** Recorded errors, newest first. */
type $ErrList = { readonly head: SyntaxErrorInfo; readonly rest: $ErrList } | null;

function $errsList(e: $ErrList): SyntaxErrorInfo[] {
  const out: SyntaxErrorInfo[] = [];
  for (; e !== null; e = e.rest) out.push(e.head);
  return out.reverse();
}

/** One stack entry: the LR state, the grammar symbol it was entered on, its value and location. */
export interface Element {
  readonly state: number;
  readonly symbol: string;
  readonly value: unknown;
  readonly loc: Loc;
}

/** An LR(0) item: production number and dot position. `String(item)` prints `expr -> "(" . expr ")"`. */
export class Item {
  readonly production: number;
  readonly dot: number;
  readonly lhs: string;
  readonly rhs: readonly string[];

  constructor(production: number, dot: number, lhs: string, rhs: readonly string[]) {
    this.production = production;
    this.dot = dot;
    this.lhs = lhs;
    this.rhs = rhs;
  }

  toString(): string {
    const rhs = [...this.rhs];
    rhs.splice(this.dot, 0, ".");
    return `${this.lhs} -> ${rhs.join(" ")}`;
  }
}

/** Parser state. It is persistent, so a saved state can be resumed at any time. */
export class Env {
  readonly $t: $Tables;
  readonly $top: $Frame;
  readonly $la: Token | null;
  readonly $x: unknown;
  readonly $errShifts: number;
  readonly $errors: $ErrList;

  constructor(t: $Tables, top: $Frame, la: Token | null, x: unknown, errShifts: number, errors: $ErrList) {
    this.$t = t;
    this.$top = top;
    this.$la = la;
    this.$x = x;
    this.$errShifts = errShifts;
    this.$errors = errors;
  }

  get state(): number {
    return this.$top.state;
  }

  get lookahead(): Token | null {
    return this.$la;
  }

  /** Errors reported so far, in input order. */
  get errors(): readonly SyntaxErrorInfo[] {
    return $errsList(this.$errors);
  }

  /** Names of the terminals that are acceptable now (excluding error). */
  expectedTokens(): string[] {
    return $expected(this).map((k) => this.$t.termNames[k]!);
  }

  /**
   * Whether feeding terminal kind next leads to at least one shift (or accept). True also if that is
   * not known after 1000 reductions.
   */
  acceptable(kind: number): boolean {
    return kind >>> 0 === kind && kind < this.$t.nTerms && $feed(this.$t, this.$top, kind) !== null;
  }

  /** Top of the stack, or null if the stack holds only the start state. */
  top(): Element | null {
    const f = this.$top;
    if (f.below === null) return null;
    return { state: f.state, symbol: $symbol(this.$t, f.state), value: f.value, loc: f.loc };
  }

  /** This state with the top stack entry removed, or null if the stack holds only the start state. */
  pop(): Env | null {
    const below = this.$top.below;
    if (below === null) return null;
    return new Env(this.$t, below, this.$la, this.$x, this.$errShifts, this.$errors);
  }

  /** Stack entries from bottom to top (the start state is not included). */
  stack(): Element[] {
    const out: Element[] = [];
    for (let f = this.$top; f.below !== null; f = f.below) {
      out.push({ state: f.state, symbol: $symbol(this.$t, f.state), value: f.value, loc: f.loc });
    }
    return out.reverse();
  }

  /** Kernel LR(0) items of a state (the current state by default). */
  items(state?: number): Item[] {
    const t = this.$t;
    const s = state ?? this.$top.state;
    const out: Item[] = [];
    const k = t.stateKernel[s]!;
    for (let i = t.kernelPtr[k]!; i < t.kernelPtr[k + 1]!; i++) {
      const p = t.items[2 * i]!;
      out.push(new Item(p, t.items[2 * i + 1]!, t.prodLhs[p]!, t.prodRhs[p]!));
    }
    return out;
  }

  /** A production as a completed item (the dot at the end), e.g. that of AboutToReduce. */
  production(production: number): Item {
    const rhs = this.$t.prodRhs[production]!;
    return new Item(production, rhs.length, this.$t.prodLhs[production]!, rhs);
  }
}

/** A step of the checkpoint API (§8 of polypact's design). `T` is the type of the start rule's value. */
export type Checkpoint<T> = InputNeeded<T> | Shifting<T> | AboutToReduce<T> | HandlingError<T> | Accepted<T> | Rejected;

/** The parser needs the next token: `offer` it. */
export class InputNeeded<T> {
  readonly kind = "InputNeeded";
  readonly env: Env;
  declare readonly $value?: T;

  constructor(env: Env) {
    this.env = env;
  }

  /** Feed the next token. */
  offer(token: Token): Checkpoint<T> {
    const e = this.env;
    let errs = e.$errors;
    token = $known(e.$t, token);
    if (token.kind === 1) {
      // An error token from the lexer has already been diagnosed: record it as is
      errs = { head: $tokenError(token), rest: errs };
    }
    return $decide(new Env(e.$t, e.$top, token, e.$x, e.$errShifts, errs)) as Checkpoint<T>;
  }
}

/** The parser is about to shift the lookahead (an observation point). */
export class Shifting<T> {
  readonly kind = "Shifting";
  readonly before: Env;
  readonly after: Env;
  declare readonly $value?: T;

  constructor(before: Env, after: Env) {
    this.before = before;
    this.after = after;
  }

  resume(): Checkpoint<T> {
    return $decide(this.after) as Checkpoint<T>;
  }
}

/** The parser is about to reduce by `production` (an observation point). */
export class AboutToReduce<T> {
  readonly kind = "AboutToReduce";
  readonly env: Env;
  readonly production: number;
  declare readonly $value?: T;

  constructor(env: Env, production: number) {
    this.env = env;
    this.production = production;
  }

  /** Perform the reduction and continue. */
  resume(): Checkpoint<T> {
    try {
      return $decide($reduce(this.env, this.production)) as Checkpoint<T>;
    } catch (e) {
      const ae = $asActionError(e, NO_LOC);
      const info = $syntaxError(ae.loc, ae.message, [], "");
      return new HandlingError<T>(this.env, info, info, this.env.$t.prods[this.production]![1], false);
    }
  }
}

/**
 * An error was detected; `resume()` performs yacc-style recovery. `error` is the error this step
 * reports, or null when the report is suppressed (fewer than 3 tokens shifted since the previous
 * error) or was already made by the lexer.
 */
export class HandlingError<T> {
  readonly kind = "HandlingError";
  readonly env: Env;
  readonly error: SyntaxErrorInfo | null;
  /** Value of the error symbol to shift */
  readonly $info: SyntaxErrorInfo;
  /** Number of stack entries to drop first (the right-hand side of a failed action) */
  readonly $pop: number;
  /** The lookahead is a lexer error token: consume it rather than keep it */
  readonly $consume: boolean;
  declare readonly $value?: T;

  constructor(env: Env, error: SyntaxErrorInfo | null, info: SyntaxErrorInfo, pop: number, consume: boolean) {
    this.env = env;
    this.error = error;
    this.$info = info;
    this.$pop = pop;
    this.$consume = consume;
  }

  resume(): Checkpoint<T> {
    return $recover(this) as Checkpoint<T>;
  }
}

/** The input was accepted. */
export class Accepted<T> {
  readonly kind = "Accepted";
  readonly value: T;
  readonly errors: readonly SyntaxErrorInfo[];

  constructor(value: T, errors: readonly SyntaxErrorInfo[]) {
    this.value = value;
    this.errors = errors;
  }
}

/** Recovery failed. `error` is the first reported error. */
export class Rejected {
  readonly kind = "Rejected";
  readonly error: ParseError;
  readonly errors: readonly SyntaxErrorInfo[];

  constructor(error: ParseError, errors: readonly SyntaxErrorInfo[]) {
    this.error = error;
    this.errors = errors;
  }
}

type $Cp = Checkpoint<unknown>;

/** An error thrown by an action or extern, located at loc if it carries no location. */
function $asActionError(e: unknown, loc: Loc): $ActionError {
  if (e instanceof $ActionError) return e;
  if (e instanceof ActionError) return new $ActionError(e.message, loc);
  throw e;
}

/** What f returns; an extern's error in it is at loc. */
function $externAt<T>(loc: Loc, f: () => T): T {
  try {
    return f();
  } catch (e) {
    throw $asActionError(e, loc);
  }
}

function $start<T>(t: $Tables, state: number, x: unknown): InputNeeded<T> {
  return new InputNeeded<T>(new Env(t, new $Frame(state, null, NO_LOC, null), null, x, 0, null));
}

function $tokenError(tok: Token): SyntaxErrorInfo {
  const v = tok.value as { tag?: unknown } | null;
  if (v !== null && typeof v === "object" && v.tag === "SyntaxError") return v as SyntaxErrorInfo;
  return $syntaxError(tok.loc, "invalid token", [], $pyRepr(tok.text));
}

function $decide(env: Env): $Cp {
  const la = env.$la;
  const t = env.$t;
  // Right after a recovery the token is read first: if the action fails, that token is discarded, so
  // recovery comes to an end
  if (env.$top.state >= t.reducing && (la !== null || env.$errShifts < $ERR_SHIFTS)) {
    return new AboutToReduce(env, t.actDefault[env.$top.state]!);
  }
  if (la === null) return new InputNeeded(env);
  const code = $act(t, env.$top.state, la.kind);
  if (code === $NONE) {
    if (la.kind === 1) return new HandlingError(env, null, $tokenError(la), 0, true);
    const info = $syntaxErrorOf(env);
    if (env.$errShifts === 0) return new HandlingError(env, info, info, 0, false);
    // Suppressed: the error symbol keeps carrying the most recently reported error
    const last = env.$errors !== null ? env.$errors.head : info;
    return new HandlingError(env, null, last, 0, false);
  }
  if (code >= 0) {
    let value: unknown;
    let n: number;
    if (la.kind === 1) {
      value = $tokenError(la);
      n = $ERR_SHIFTS;
    } else {
      value = la.value;
      n = Math.max(env.$errShifts - 1, 0);
    }
    return new Shifting(env, new Env(t, new $Frame(code, value, la.loc, env.$top), null, env.$x, n, env.$errors));
  }
  if (code === -1) return new Accepted(env.$top.value, env.errors);
  return new AboutToReduce(env, -code - 2);
}

/** The production if every action of the state reduces by it, else -1. */
function $onlyReduction(t: $Tables, s: number): number {
  let prod = -1;
  for (let k = 0; k < t.nTerms; k++) {
    const code = $act(t, s, k);
    if (code === $NONE) continue;
    if (code > -2 || (prod >= 0 && -code - 2 !== prod)) return -1;
    prod = -code - 2;
  }
  return prod;
}

/**
 * yacc-style recovery: pop to a state that can shift error, then shift it. The location of the shifted
 * error symbol spans the popped entries and the lookahead. The lookahead is discarded when no token
 * has been shifted since the last recovery. Before anything is popped, states that can only reduce
 * are reduced (default reductions), so phrases completed just before the error are kept.
 */
function $recover(h: HandlingError<unknown>): $Cp {
  const e = h.env;
  const t = e.$t;
  let errors = e.$errors;
  if (h.error !== null) errors = { head: h.error, rest: errors };
  let lo: Pos | null = null;
  let hi: Pos | null = null;
  const cover = (loc: Loc): void => {
    if (lo === null || loc.start.offset < lo.offset) lo = loc.start;
    if (hi === null || loc.end.offset > hi.offset) hi = loc.end;
  };
  const reject = (): Rejected => {
    const errs = $errsList(errors);
    return new Rejected(new ParseError(errs[0] ?? h.$info), errs);
  };
  let top = e.$top;
  for (let i = 0; i < h.$pop; i++) {
    cover(top.loc);
    top = top.below!;
  }
  let la = e.$la;
  if (la !== null) {
    cover(la.loc);
    if (h.$consume) {
      la = null;
    } else if (e.$errShifts === $ERR_SHIFTS) {
      // Recovery just happened and this token still does not fit: discard it
      if (la.kind === 0) return reject();
      la = null;
    }
  }
  let popped = false;
  let code: number;
  for (;;) {
    code = $act(t, top.state, 1);
    if (code !== $NONE && code >= 0) break;
    const red = popped ? -1 : $onlyReduction(t, top.state);
    if (red >= 0) {
      // Default reduction: the state can only reduce, so finish that phrase instead of discarding it
      try {
        top = $reduceFrame(t, top, red, e.$x);
      } catch (ex) {
        const ae = $asActionError(ex, NO_LOC);
        errors = { head: $syntaxError(ae.loc, ae.message, [], ""), rest: errors };
        for (let i = 0; i < t.prods[red]![1]; i++) {
          cover(top.loc);
          top = top.below!;
        }
        popped = true;
      }
      continue;
    }
    if (top.below === null) return reject();
    cover(top.loc);
    top = top.below;
    popped = true;
  }
  const loc = lo !== null && hi !== null ? new Loc(lo, hi) : new Loc(top.loc.end, top.loc.end);
  return new Shifting(e, new Env(t, new $Frame(code, h.$info, loc, top), la, e.$x, $ERR_SHIFTS, errors));
}

function $reduce(env: Env, prod: number): Env {
  return new Env(env.$t, $reduceFrame(env.$t, env.$top, prod, env.$x), env.$la, env.$x, env.$errShifts, env.$errors);
}

function $reduceFrame(t: $Tables, f: $Frame, prod: number, x: unknown): $Frame {
  const [lhs, n, fn] = t.prods[prod]!;
  if (fn === $mFirst && n === 1) {
    // The production renames its one symbol: the value and location stay
    const below = f.below!;
    return new $Frame($goto(t, below.state, lhs), f.value, f.loc, below);
  }
  const vals: unknown[] = new Array(n);
  const locs: Loc[] = new Array(n);
  for (let i = n - 1; i >= 0; i--) {
    vals[i] = f.value;
    locs[i] = f.loc;
    f = f.below!;
  }
  const loc = n > 0 ? new Loc(locs[0]!.start, locs[n - 1]!.end) : new Loc(f.loc.end, f.loc.end);
  let value: unknown;
  try {
    value = fn(vals, locs, loc, x);
  } catch (e) {
    throw $asActionError(e, loc);
  }
  return new $Frame($goto(t, f.state, lhs), value, loc, f);
}

/**
 * The reductions one terminal may cause when it is only tried. With more, it counts as taken: an error
 * must not cost a walk down a stack as deep as the input is long for each terminal.
 */
const $TRIAL_STEPS = 1000;

/**
 * Run the reductions terminal kind causes and shift it, on states only (no values). Null if kind is an
 * error there. Accepting returns the frame unchanged.
 */
function $feed(t: $Tables, top: $Frame, kind: number): $Frame | null {
  for (let steps = 0; ; steps++) {
    const code = $act(t, top.state, kind);
    if (code === $NONE) return null;
    if (code === -1) return top;
    if (code >= 0) return new $Frame(code, null, top.loc, top);
    if (steps === $TRIAL_STEPS) return top;
    const [lhs, n] = t.prods[-code - 2]!;
    let f = top;
    for (let i = 0; i < n; i++) f = f.below!;
    top = new $Frame($goto(t, f.state, lhs), null, f.loc, f);
  }
}

/**
 * The terminals of the state's row that the parser would take with this stack, but for error: a
 * lookahead of a reduction may be an error after it, since a state serves several contexts.
 */
function $expected(env: Env): number[] {
  const kinds: number[] = [];
  for (let k = 0; k < env.$t.nTerms; k++) {
    if (k !== 1 && $feed(env.$t, env.$top, k) !== null) kinds.push(k);
  }
  return kinds;
}

/** With more alternatives than this, a message does not name what is expected. */
const $MAX_ALTERNATIVES = 8;

/**
 * What a message says that the states at expect, whose terminals are kinds ("": nothing), and whether
 * that is a single category. A category stands for its terminals only if all of them are in kinds.
 */
function $describe(t: $Tables, at: readonly number[], kinds: readonly number[]): [string, boolean] {
  const names: string[] = [];
  let rest = kinds;
  const list = at.flatMap((s) => {
    const i = t.errExpects[t.stateError[s]!]!;
    return Array.from({ length: t.cats[i]! }, (_, j) => t.cats[i + 1 + j]!);
  });
  for (const c of list) {
    const terms = Array.from({ length: t.cats[c + 1]! }, (_, j) => t.cats[c + 2 + j]!);
    if (!terms.every((k) => kinds.includes(k)) || !terms.some((k) => rest.includes(k))) continue;
    rest = rest.filter((k) => !terms.includes(k));
    const name = t.catNames[t.cats[c]!]!;
    if (!names.includes(name)) names.push(name);
  }
  const single = names.length === 1 && rest.length === 0;
  names.push(...rest.map((k) => t.termNames[k]!));
  if (names.length > $MAX_ALTERNATIVES) return ["", false];
  const last = names.pop();
  if (last === undefined) return ["", false];
  return [names.length === 0 ? last : names.join(", ") + " or " + last, single];
}

function $syntaxErrorOf(env: Env): SyntaxErrorInfo {
  const la = env.$la!;
  const t = env.$t;
  const s = env.$top.state;
  const found = la.kind === 0 ? "end of input" : t.termNames[la.kind]!;
  const kinds = $expected(env);
  // Tokens whose insertion would let the parser take the lookahead
  const fits: number[] = [];
  for (const k of kinds) {
    const f = k > 1 ? $feed(t, env.$top, k) : null;
    if (f !== null && $feed(t, f, la.kind) !== null) fits.push(k);
  }
  const [desc, single] = $describe(t, [s], kinds);
  const r = t.stateError[s]!;
  let msg = "";
  if (!single && fits.length === 1) {
    const where = la.kind === 0 ? "at end of input" : "before " + found;
    msg = `expected ${t.termNames[fits[0]!]} ${where}`;
  }
  if (!msg) {
    msg = desc ? `expected ${desc}${t.errCtx[r]}, found ${found}` : `unexpected ${found}${t.errCtx[r]}`;
  }
  // The innermost unclosed bracket, if inserting its closing bracket would fix the error
  const pending: number[] = [];
  for (let fr: $Frame | null = env.$top; fr !== null && fr.below !== null; fr = fr.below) {
    const b = t.errBracket[t.stateError[fr.state]!]!;
    if (b < 0) {
      pending.push(-b);
    } else if (b > 0) {
      if (pending.length === 0) {
        if (fits.includes(b)) {
          const p = fr.loc.start;
          msg += `; ${$symbol(t, fr.state)} at ${p.line}:${p.col} has no matching ${t.termNames[b]}`;
        }
        break;
      }
      if (pending.pop() !== b) break;
    }
  }
  return $syntaxError(la.loc, msg, kinds.map((k) => t.termNames[k]!), found);
}

/** The result of the fast loop: the value, or the checkpoint at the first error (and a lexer error token still to offer). */
type $FastResult = { readonly ok: true; readonly value: unknown } | { readonly ok: false; readonly cp: $Cp; readonly tok: Token | null };

/**
 * The parsing loop without checkpoints: a mutable stack, no intermediate objects. At the first error
 * it returns the checkpoint the checkpoint API would have reached there, so recovery and messages are
 * unchanged. For an error token from the lexer the checkpoint is InputNeeded and the token is returned.
 */
function $fast(t: $Tables, state: number, next: () => Token, x: unknown): $FastResult {
  const actBase = t.actBase;
  const actCols = t.actCols;
  const actCodes = t.actCodes;
  const gotoBase = t.gotoBase;
  const gotoCodes = t.gotoCodes;
  const prods = t.prods;
  const nProds = prods.length;
  const states: number[] = [state];
  const values: unknown[] = [null];
  const locs: Loc[] = [NO_LOC];
  const reducing = t.reducing;
  // The next token, once it is read
  let tok: Token | null = null;
  for (;;) {
    let p: number;
    if (state >= reducing) {
      p = t.actDefault[state]!;
    } else {
      if (tok === null) {
        tok = next();
        if (tok.kind === 1) {
          return { ok: false, cp: new InputNeeded($envOf(t, states, values, locs, null, x)), tok };
        }
      }
      const kind = tok.kind;
      const ai = actBase[state]! + kind;
      if (actCols[ai] !== kind) {
        return { ok: false, cp: $decide($envOf(t, states, values, locs, tok, x)), tok: null };
      }
      const code = actCodes[ai]!;
      if (code >= 0) {
        state = code;
        states.push(code);
        values.push(tok.value);
        locs.push(tok.loc);
        tok = null;
        continue;
      }
      if (code === -1) {
        return { ok: true, value: values[values.length - 1] };
      }
      p = -code - 2;
      if (p === nProds) p = t.actDefault[state]!;
    }
    const [lhs, n, fn] = prods[p]!;
    if (fn === $mFirst && n === 1) {
      // The production renames its one symbol: the value and location stay
      state = gotoCodes[gotoBase[states[states.length - 2]!]! + lhs]!;
      states[states.length - 1] = state;
      continue;
    }
    let sts: number[];
    let vals: unknown[];
    let ls: Loc[];
    let loc: Loc;
    if (n > 0) {
      const m = states.length - n;
      sts = states.splice(m, n);
      vals = values.splice(m, n);
      ls = locs.splice(m, n);
      loc = n === 1 ? ls[0]! : new Loc(ls[0]!.start, ls[n - 1]!.end);
    } else {
      sts = [];
      vals = [];
      ls = [];
      const end = locs[locs.length - 1]!.end;
      loc = new Loc(end, end);
    }
    let value: unknown;
    try {
      value = fn(vals, ls, loc, x);
    } catch (e) {
      const ae = $asActionError(e, loc);
      const info = $syntaxError(ae.loc, ae.message, [], "");
      const env = $envOf(t, states.concat(sts), values.concat(vals), locs.concat(ls), tok, x);
      return { ok: false, cp: new HandlingError(env, info, info, n, false), tok: null };
    }
    state = gotoCodes[gotoBase[states[states.length - 1]!]! + lhs]!;
    states.push(state);
    values.push(value);
    locs.push(loc);
  }
}

/** The persistent Env of a mutable stack. */
function $envOf(t: $Tables, states: readonly number[], values: readonly unknown[], locs: readonly Loc[], la: Token | null, x: unknown): Env {
  let f: $Frame | null = null;
  for (let i = 0; i < states.length; i++) f = new $Frame(states[i]!, values[i], locs[i]!, f);
  return new Env(t, f!, la, x, 0, null);
}

/** Parse without recovery: throw ParseError at the first error. */
function $run(t: $Tables, state: number, tokens: Iterable<Token>, x: unknown): unknown {
  const r = $fast(t, state, $source(t, tokens), x);
  if (r.ok) return r.value;
  if (r.tok !== null) throw new ParseError($tokenError(r.tok));
  const cp = r.cp;
  if (cp instanceof HandlingError) throw new ParseError(cp.error ?? cp.$info);
  return $unreachable();
}

/** A nonterminal a repair inserts: pushed onto the stack with its #[missing] value. */
interface $Insert {
  readonly nt: number;
  readonly value: unknown;
  readonly loc: Loc;
}

/** Parse with error recovery; never throws ParseError. */
function $runRecover<T, D>(t: $Tables, state: number, tokens: Iterable<Token>, x: unknown): ParseResult<T, D> {
  const next = $source(t, tokens);
  const r = $fast(t, state, next, x);
  if (r.ok) return $result(r.value as T, [], true, []);
  let cp = r.cp;
  if (r.tok !== null) cp = (cp as InputNeeded<unknown>).offer(r.tok);
  // Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
  const pending: (Token | $Insert)[] = [];
  const buf: Token[] = [];
  // The token after a repair is not repaired again: an action may fail there, and the parser would
  // find the same repair for ever. So this counts the tokens offered since the last repair.
  let since = 2;
  for (;;) {
    switch (cp.kind) {
      case "InputNeeded": {
        if (pending.length === 0) since++;
        const nxt = pending.shift() ?? buf.shift() ?? next();
        if ("nt" in nxt) {
          const e = cp.env;
          const fr = new $Frame($goto(t, e.$top.state, nxt.nt), nxt.value, nxt.loc, e.$top);
          cp = $decide(new Env(e.$t, fr, e.$la, e.$x, e.$errShifts, e.$errors));
        } else {
          cp = cp.offer(nxt);
        }
        break;
      }
      case "HandlingError":
        if (t.repairTerms.length > 0 && !cp.$consume && since >= 2 && pending.length === 0 && $unfit(cp.env)) {
          const rep: $Cp | null = $tryRepair(cp, pending, buf, next);
          if (rep !== null) since = 0;
          cp = rep ?? cp.resume();
        } else {
          cp = cp.resume();
        }
        break;
      case "Shifting":
      case "AboutToReduce":
        cp = cp.resume();
        break;
      case "Accepted":
        return $result(cp.value as T, cp.errors, true, []);
      case "Rejected":
        return $result<T, D>(null, cp.errors, false, []);
    }
  }
}

// ---------------- Repairs (#[repair]) ----------------
//
// At a syntax error, before yacc-style recovery, look for the cheapest edit at the error point: delete
// some of the next tokens, then insert symbols, so that the next $REPAIR_CHECK tokens are shifted (or the
// input is accepted). Costs 1 to $REPAIR_COST are tried in turn, and for each the number of deletions from
// 0 up; insertions are enumerated depth-first in symbol order (nonterminals with #[missing] first, then
// terminals, each by number). Each simulated step costs one unit of $REPAIR_BUDGET, so every language
// stops at the same point and finds the same repair.

const $REPAIR_COST = 3;
const $REPAIR_CHECK = 3;
const $REPAIR_BUDGET = 4000;

/** Feed a terminal on states only: [0, frame] after a shift, [1, frame] on accept, [2, frame] on an error. */
function $repairStep(t: $Tables, top: $Frame, kind: number): [number, $Frame] {
  for (;;) {
    const code = $act(t, top.state, kind);
    if (code === $NONE) return [2, top];
    if (code === -1) return [1, top];
    if (code >= 0) return [0, new $Frame(code, null, top.loc, top)];
    const [lhs, n] = t.prods[-code - 2]!;
    let f = top;
    for (let i = 0; i < n; i++) f = f.below!;
    top = new $Frame($goto(t, f.state, lhs), null, f.loc, f);
  }
}

/**
 * The repair at the error: [number of tokens deleted, symbols inserted: a terminal k as k, a
 * nonterminal n as -n - 1], or null. toks are the erroneous token and the ones after it.
 */
function $repairSearch(t: $Tables, top: $Frame, toks: readonly Token[]): [number, number[]] | null {
  const cands: number[] = t.repairNts.map(([n]) => -n - 1);
  for (let k = 2; k < t.repairTerms.length; k++) {
    if (t.repairTerms[k] !== -1) cands.push(k);
  }
  let budget = $REPAIR_BUDGET;
  const check = (fr: $Frame, d: number): boolean => {
    for (const tok of toks.slice(d, d + $REPAIR_CHECK)) {
      budget--;
      const [st, nf] = $repairStep(t, fr, tok.kind);
      if (st === 2) return false;
      if (st === 1) return true;
      fr = nf;
    }
    return true;
  };
  const dfs = (fr: $Frame, n: number, seq: number[], d: number): number[] | null => {
    if (n === 0) return check(fr, d) ? seq : null;
    for (const c of cands) {
      if (budget <= 0) return null;
      budget--;
      let nf: $Frame;
      if (c >= 0) {
        const [st, f2] = $repairStep(t, fr, c);
        if (st !== 0) continue;
        nf = f2;
      } else {
        const to = $goto(t, fr.state, -c - 1);
        if (to < 0) continue;
        nf = new $Frame(to, null, fr.loc, fr);
      }
      const r = dfs(nf, n - 1, [...seq, c], d);
      if (r !== null) return r;
    }
    return null;
  };
  for (let cost = 1; cost <= $REPAIR_COST; cost++) {
    for (let d = 0; d <= cost; d++) {
      if (d > 0 && (d >= toks.length || toks[d - 1]!.kind === 0)) break;
      const r = dfs(top, cost - d, [], d);
      if (r !== null) return [d, r];
      if (budget <= 0) return null;
    }
  }
  return null;
}

/**
 * Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
 * input repairs.
 */
function $unfit(env: Env): boolean {
  const s = env.$top.state;
  return env.$la !== null && s < env.$t.reducing && $act(env.$t, s, env.$la.kind) === $NONE;
}

/**
 * Repair the error of h if possible: record it, drop the deleted tokens (the lookahead and the first
 * ones of buf, which holds tokens read ahead) and queue the inserted symbols in pending. Null if there
 * is no repair (then yacc-style recovery takes over). The tokens looked at end at the end of input or
 * before a lexer error token.
 */
function $tryRepair(h: HandlingError<unknown>, pending: (Token | $Insert)[], buf: Token[], next: () => Token): $Cp | null {
  const e = h.env;
  const t = e.$t;
  const la = e.$la!;
  const toks: Token[] = [la];
  while (toks.length < $REPAIR_COST + $REPAIR_CHECK && toks[toks.length - 1]!.kind !== 0) {
    const k = toks.length - 1;
    if (k === buf.length) buf.push(next());
    if (buf[k]!.kind === 1) break;
    toks.push(buf[k]!);
  }
  const found = $repairSearch(t, e.$top, toks);
  if (found === null) return null;
  const [d, seq] = found;
  const at = toks[d]!.loc.start;
  const loc = new Loc(at, at);
  const inserted: (Token | $Insert)[] = [];
  try {
    for (const c of seq) {
      if (c >= 0) {
        const code = t.repairTerms[c]!;
        const v = code === -2 ? null : t.prods[code]![2]([], [], loc, e.$x);
        inserted.push({ kind: c, value: v, loc, text: "" });
      } else {
        const p = t.repairNts.find(([n]) => n === -c - 1)![1];
        inserted.push({ nt: -c - 1, value: t.prods[p]![2]([], [], loc, e.$x), loc });
      }
    }
  } catch (ex) {
    if (ex instanceof $ActionError || ex instanceof ActionError) return null;
    throw ex;
  }
  const names = seq.map((c) => (c >= 0 ? t.termNames[c]! : t.ntNames[-c - 1]!));
  const deleted = toks.slice(0, d).map((tok) => (tok.kind !== 0 ? t.termNames[tok.kind]! : "end of input"));
  let how: string;
  if (deleted.length === 0) {
    how = "inserting " + names.join(" ");
  } else if (names.length === 0) {
    how = "deleting " + deleted.join(" ");
  } else {
    how = "replacing " + deleted.join(" ") + " with " + names.join(" ");
  }
  let errors = e.$errors;
  if (h.error !== null) {
    const er = h.error;
    errors = { head: $syntaxError(er.loc, `${er.message} (repaired by ${how})`, er.expected, er.found), rest: errors };
  }
  // The deleted tokens: the lookahead and the first d - 1 read-ahead tokens
  if (d > 0) {
    buf.splice(0, d - 1);
  } else {
    buf.unshift(la);
  }
  pending.push(...inserted);
  return new InputNeeded(new Env(t, e.$top, null, e.$x, e.$errShifts, errors));
}

// ---------------- GLR ----------------
//
// A graph-structured stack (GSS): a node per (position, state), an edge per stack entry. Reductions are
// recorded as derivations on edges and evaluated once the parse is complete, so that a reading that
// turns out to be ambiguous can be resolved (#[prefer]) before any action runs. Every language runs
// exactly this algorithm, so results and errors are identical.

/**
 * The work of the parser is limited: it makes at most this many reductions for each token it has
 * read, and for $GLR_TOKENS more. (C++ takes about 10 per token.)
 */
const $GLR_LIMIT = 200;
const $GLR_TOKENS = 1000;

class $GNode {
  readonly state: number;
  /** End of the input read when the node was reached (where empty right-hand sides are) */
  readonly end: Pos;
  /** The number of that token */
  readonly at: number;
  readonly edges: $GEdge[] = [];
  /** Once there are many edges: by the node they lead to */
  tos: Map<$GNode, $GEdge> | null = null;

  constructor(state: number, end: Pos, at: number) {
    this.state = state;
    this.end = end;
    this.at = at;
  }

  add(e: $GEdge): void {
    this.edges.push(e);
    if (this.tos !== null) this.tos.set(e.to, e);
  }

  /** The edge to a node, of a node whose edges were all made at this token */
  edgeTo(to: $GNode): $GEdge | undefined {
    if (this.edges.length < 8) return this.edges.find((e) => e.to === to);
    if (this.tos === null) this.tos = new Map(this.edges.map((e) => [e.to, e]));
    return this.tos.get(to);
  }
}

interface $GDeriv {
  readonly prod: number;
  readonly kids: readonly $GEdge[];
  /** End position of the node the derivation starts from */
  readonly end: Pos;
}

class $GEdge {
  /** In the order they are made */
  readonly num: number;
  /** Of the node it is an edge of */
  readonly state: number;
  readonly to: $GNode;
  readonly leaf: Token | null;
  readonly derivs: $GDeriv[];
  /** Number of #[prefer] productions in the best reading (-1: not computed yet) */
  score: number = -1;
  /** The first of the best readings, and how many there are */
  best: $GDeriv | null = null;
  ties: number = 0;
  done: boolean = false;
  value: unknown = null;
  loc: Loc = NO_LOC;

  constructor(num: number, state: number, to: $GNode, leaf: Token | null, derivs: $GDeriv[]) {
    this.num = num;
    this.state = state;
    this.to = to;
    this.leaf = leaf;
    this.derivs = derivs;
  }
}

/** Reductions so far, and how many there may be */
interface $GWork {
  done: number;
  max: number;
}

class $GlrFail {
  readonly info: SyntaxErrorInfo;

  constructor(info: SyntaxErrorInfo) {
    this.info = info;
  }
}

function $glrActions(t: $Tables, state: number, kind: number): readonly number[] {
  const code = $act(t, state, kind);
  if (code === $NONE) return [];
  const more = t.extra.get(state * t.nTerms + kind);
  return more === undefined ? [code] : [code, ...more];
}

/**
 * Every path of k edges with numbers below bound down from n, in edge order, with the node it ends at
 * and its edges left to right. With via, only the paths through that edge. empty: the edges made at
 * this token that lead to a node of this token (readings of nothing). So each path is found once, by
 * its newest edge.
 */
function $glrPaths(n: $GNode, k: number, via: $GEdge | null, bound: number, empty: readonly $GEdge[], work: $GWork): [$GNode, $GEdge[]][] {
  const out: [$GNode, $GEdge[]][] = [];
  if (via === null && k < 2) {
    // Most reductions
    if (k === 0) out.push([n, []]);
    else {
      for (const e of n.edges) {
        if (e.num >= bound) break;
        out.push([e.to, [e]]);
      }
    }
    work.done += out.length;
    return out;
  }
  const kids: $GEdge[] = [];
  const go = (node: $GNode, k: number): void => {
    if (k === 0) {
      work.done++;
      out.push([node, [...kids].reverse()]);
      return;
    }
    for (const e of node.edges) {
      if (e.num >= bound || work.done > work.max) break;
      kids.push(e);
      go(e.to, k - 1);
      kids.pop();
    }
  };
  if (via === null) {
    go(n, k);
    return out;
  }
  // Only an edge made at this token leads to a node that via may start from. (A state has one node for
  // each token.)
  const find = (node: $GNode, k: number): void => {
    if (k === 0) return;
    for (const e of empty) {
      if (e.num >= via.num || work.done > work.max) break;
      if (e.state === node.state) {
        kids.push(e);
        find(e.to, k - 1);
        kids.pop();
      }
    }
    if (via.state === node.state) {
      kids.push(via);
      go(via.to, k - 1);
      kids.pop();
    }
  };
  find(n, k);
  return out;
}

/** Parse with a GSS; throws $GlrFail on a syntax error, an ambiguity or an action error. */
function $glrParse(t: $Tables, state: number, tokens: Iterable<Token>, limit: number, x: unknown): unknown {
  const next = $source(t, tokens);
  let frontier: $GNode[] = [new $GNode(state, NO_LOC.end, 0)];
  let end = NO_LOC.end;
  let num = 0;
  const work: $GWork = { done: 0, max: 0 };
  for (let at = 0; ; at++) {
    const tok = next();
    const kind = tok.kind;
    if (kind === 1) throw new $GlrFail($tokenError(tok));
    // Reductions, until no node at this position can reduce any more
    const live = [...frontier];
    const queue: [$GNode, number, $GEdge | null, number][] = [];
    const empty: $GEdge[] = [];
    work.max = limit > 0 ? limit * (at + 1 + $GLR_TOKENS) : Infinity;
    for (const n of frontier) {
      for (const code of $glrActions(t, n.state, kind)) {
        if (code <= -2) queue.push([n, -code - 2, null, num]);
      }
    }
    for (let qi = 0; qi < queue.length; qi++) {
      const [n, p, via, bound] = queue[qi]!;
      const [lhs, size] = t.prods[p]!;
      const paths = $glrPaths(n, size, via, bound, empty, work);
      if (work.done > work.max) throw new $GlrFail($syntaxError(tok.loc, `too ambiguous: gave up after ${work.max} reductions`, [], ""));
      for (const [pred, kids] of paths) {
        const s2 = $goto(t, pred.state, lhs);
        const d: $GDeriv = { prod: p, kids, end: pred.end };
        const m = frontier.find((y) => y.state === s2);
        if (m === undefined) {
          const nm = new $GNode(s2, end, at);
          const e = new $GEdge(num++, s2, pred, null, [d]);
          nm.add(e);
          if (pred.at === at) empty.push(e);
          frontier.push(nm);
          for (const code of $glrActions(t, s2, kind)) {
            if (code <= -2) queue.push([nm, -code - 2, null, num]);
          }
          continue;
        }
        const old = m.edgeTo(pred);
        if (old !== undefined) {
          // Another reading of the same symbol over the same input
          old.derivs.push(d);
          continue;
        }
        const e = new $GEdge(num++, s2, pred, null, [d]);
        m.add(e);
        // Paths through the new edge may allow reductions already done elsewhere: from its node, and
        // from those that readings of nothing lead there from
        for (const y of empty.length > 0 ? frontier : [m]) {
          for (const code of $glrActions(t, y.state, kind)) {
            if (code <= -2 && t.prods[-code - 2]![1] > 0) queue.push([y, -code - 2, e, num]);
          }
        }
        if (pred.at === at) empty.push(e);
      }
    }
    if (kind === 0) {
      for (const n of frontier) {
        if ($glrActions(t, n.state, 0).includes(-1)) return $glrEval(t, n.edges[0]!, x);
      }
    }
    // Shift
    const nxt: $GNode[] = [];
    for (const n of frontier) {
      for (const code of $glrActions(t, n.state, kind)) {
        if (code >= 0) {
          let m = nxt.find((y) => y.state === code);
          if (m === undefined) {
            m = new $GNode(code, tok.loc.end, at + 1);
            nxt.push(m);
          }
          m.add(new $GEdge(num++, code, n, tok, []));
        }
      }
    }
    if (nxt.length === 0) throw new $GlrFail($glrSyntaxError(t, frontier, live, tok));
    frontier = nxt;
    end = tok.loc.end;
  }
}

/** Whether a stack that ends in one of the nodes from takes terminal kind, as $feed. */
function $glrTakes(t: $Tables, from: readonly $GNode[], kind: number): boolean {
  const todo = [...from];
  const first = todo.length;
  for (let i = 0; i < todo.length; i++) {
    for (const code of $glrActions(t, todo[i]!.state, kind)) {
      if (code >= -1) return true;
      const [lhs, size] = t.prods[-code - 2]!;
      let at = new Set([todo[i]!]);
      for (let j = 0; j < size; j++) {
        const below = new Set<$GNode>();
        for (const n of at) for (const e of n.edges) below.add(e.to);
        at = below;
      }
      for (const to of at) {
        const state = $goto(t, to.state, lhs);
        if (todo.some((n, j) => j >= first && n.state === state && n.edges[0]!.to === to)) continue;
        if (todo.length - first === $TRIAL_STEPS) return true;
        const n = new $GNode(state, NO_LOC.end, 0);
        n.add(new $GEdge(0, state, to, null, []));
        todo.push(n);
      }
    }
  }
  return false;
}

/**
 * live: the nodes of the frontier before the reductions that the token caused. What they take is
 * expected. What was just read is that of the first stack that died.
 */
function $glrSyntaxError(t: $Tables, frontier: readonly $GNode[], live: readonly $GNode[], tok: Token): SyntaxErrorInfo {
  const kind = tok.kind;
  let dead = frontier.filter((n) => $glrActions(t, n.state, kind).length === 0);
  if (dead.length === 0) dead = [...frontier];
  const r = t.stateError[dead[0]!.state]!;
  const found = kind === 0 ? "end of input" : t.termNames[kind]!;
  const kinds: number[] = [];
  for (let k = 0; k < t.nTerms; k++) {
    if (k !== 1 && $glrTakes(t, live, k)) kinds.push(k);
  }
  const [desc] = $describe(t, [dead[0]!, ...frontier].map((n) => n.state), kinds);
  let msg: string;
  if (desc) {
    msg = `expected ${desc}${t.errCtx[r]}, found ${found}`;
  } else {
    msg = `unexpected ${found}${t.errCtx[r]}`;
  }
  return $syntaxError(tok.loc, msg, kinds.map((k) => t.termNames[k]!), found);
}

/** The input an edge covers, following its first reading (for ambiguity reports). */
function $glrSpan(e: $GEdge): Loc {
  const edge = (e: $GEdge, last: boolean): Pos => {
    for (;;) {
      if (e.leaf !== null) return last ? e.leaf.loc.end : e.leaf.loc.start;
      const d = e.derivs[0]!;
      if (d.kids.length === 0) return d.end;
      e = last ? d.kids[d.kids.length - 1]! : d.kids[0]!;
    }
  };
  return new Loc(edge(e, false), edge(e, true));
}

/**
 * Find the best readings of every edge below root, and score it by them: the number of #[prefer]
 * productions they contain. The highest score is the best.
 */
function $glrScores(t: $Tables, root: $GEdge): void {
  const stack: [$GEdge, boolean][] = [[root, false]];
  while (stack.length > 0) {
    const [e, ready] = stack.pop()!;
    if (e.score >= 0) continue;
    if (e.leaf !== null) {
      e.score = 0;
      continue;
    }
    if (!ready) {
      stack.push([e, true]);
      for (const d of e.derivs) {
        for (const k of d.kids) {
          if (k.score < 0) stack.push([k, false]);
        }
      }
      continue;
    }
    let score = -1;
    for (const d of e.derivs) {
      let s = t.prefer[d.prod] ? 1 : 0;
      for (const k of d.kids) s += k.score;
      if (s > score) {
        score = s;
        e.best = d;
        e.ties = 0;
      }
      if (s === score) e.ties++;
    }
    e.score = score;
  }
}

function $glrChoose(t: $Tables, e: $GEdge): $GDeriv {
  const d = e.best!;
  if (e.ties === 1) return d;
  const name = t.ntNames[t.prods[d.prod]![0]];
  throw new $GlrFail($syntaxError($glrSpan(e), `ambiguous input: ${e.ties} ways to read this as ${name}`, [], ""));
}

/** Run the actions of the chosen readings, children first and left to right (as an LR parser would). */
function $glrEval(t: $Tables, root: $GEdge, x: unknown): unknown {
  $glrScores(t, root);
  const stack: $GEdge[] = [root];
  while (stack.length > 0) {
    const e = stack[stack.length - 1]!;
    if (e.done) {
      stack.pop();
      continue;
    }
    if (e.leaf !== null) {
      e.value = e.leaf.value;
      e.loc = e.leaf.loc;
      e.done = true;
      stack.pop();
      continue;
    }
    const d = $glrChoose(t, e);
    const pending = d.kids.filter((k) => !k.done);
    if (pending.length > 0) {
      stack.push(...pending.reverse());
      continue;
    }
    const vals = d.kids.map((k) => k.value);
    const locs = d.kids.map((k) => k.loc);
    const loc = locs.length > 0 ? new Loc(locs[0]!.start, locs[locs.length - 1]!.end) : new Loc(d.end, d.end);
    try {
      e.value = t.prods[d.prod]![2](vals, locs, loc, x);
    } catch (ex) {
      const ae = $asActionError(ex, loc);
      throw new $GlrFail($syntaxError(ae.loc, ae.message, [], ""));
    }
    e.loc = loc;
    e.done = true;
    stack.pop();
  }
  return root.value;
}

/**
 * Parse with the GLR parser: throw ParseError on a syntax error or an unresolved ambiguity.
 * limit: reductions per token (0: no limit).
 */
function $glrRun(t: $Tables, state: number, tokens: Iterable<Token>, limit: number, x: unknown): unknown {
  try {
    return $glrParse(t, state, tokens, limit, x);
  } catch (e) {
    if (e instanceof $GlrFail) throw new ParseError(e.info);
    throw e;
  }
}

/** The GLR parser does not recover from errors: the result holds the first error. */
function $glrRunRecover<T, D>(t: $Tables, state: number, tokens: Iterable<Token>, limit: number, x: unknown): ParseResult<T, D> {
  try {
    return $result($glrParse(t, state, tokens, limit, x) as T, [], true, []);
  } catch (e) {
    if (e instanceof $GlrFail) return $result<T, D>(null, [e.info], false, []);
    throw e;
  }
}

// ---------------- Actions for EBNF expansions ----------------

/** A list under construction: a reversed linked list. */
type $Builder = readonly [unknown, $Builder] | null;

function $mNone(): unknown {
  return null;
}

function $mUnit(): unknown {
  return undefined;
}

function $mFirst(v: readonly unknown[]): unknown {
  return v[0];
}

/** `Some(x)` of an option of options. */
function $mSome(v: readonly unknown[]): unknown {
  return { some: v[0] };
}

function $mEmpty(): unknown {
  return [];
}

function $mSingle(v: readonly unknown[]): unknown {
  return [v[0], null];
}

function $mCons(li: number, ei: number): $ActionFn {
  return (v) => [v[ei], v[li]];
}

function $mFreeze(v: readonly unknown[]): unknown {
  const items: unknown[] = [];
  for (let b = v[0] as $Builder; b !== null; b = b[1]) items.push(b[0]);
  return items.reverse();
}

// ---------------- S-expressions (canonical form for cross-language tests) ----------------

function $sexpStr(s: string): string {
  let out = '"';
  for (const ch of s) {
    const c = ch.codePointAt(0)!;
    if (ch === '"') {
      out += '\\"';
    } else if (ch === "\\") {
      out += "\\\\";
    } else if (ch === "\n") {
      out += "\\n";
    } else if (ch === "\t") {
      out += "\\t";
    } else if (ch === "\r") {
      out += "\\r";
    } else if (c < 0x20 || c === 0x7f) {
      out += `\\u{${c.toString(16)}}`;
    } else {
      out += ch;
    }
  }
  return out + '"';
}

/** A float as Python's repr() writes it (shortest round-trip digits; exponent below 1e-4 and from 1e16). */
function $sexpFloat(f: number): string {
  if (Number.isNaN(f)) return "nan";
  if (f === Infinity) return "inf";
  if (f === -Infinity) return "-inf";
  if (f === 0) return Object.is(f, -0) ? "-0.0" : "0.0";
  const sign = f < 0 ? "-" : "";
  // The shortest digits and the decimal exponent of the first one, from JavaScript's own shortest form
  const s = String(Math.abs(f));
  const [mant, ex] = s.split("e") as [string, string | undefined];
  let exp = ex === undefined ? 0 : Number(ex);
  const dot = mant.indexOf(".");
  let digits = dot < 0 ? mant : mant.slice(0, dot) + mant.slice(dot + 1);
  exp += (dot < 0 ? mant.length : dot) - 1;
  const lead = digits.length - digits.replace(/^0+/, "").length;
  digits = digits.slice(lead).replace(/0+$/, "");
  exp -= lead;
  const decpt = exp + 1;
  if (-4 < decpt && decpt <= 16) {
    if (decpt <= 0) return `${sign}0.${"0".repeat(-decpt)}${digits}`;
    if (decpt >= digits.length) return `${sign}${digits}${"0".repeat(decpt - digits.length)}.0`;
    return `${sign}${digits.slice(0, decpt)}.${digits.slice(decpt)}`;
  }
  const m = digits.length > 1 ? `${digits[0]}.${digits.slice(1)}` : digits;
  return `${sign}${m}e${exp < 0 ? "-" : "+"}${String(Math.abs(exp)).padStart(2, "0")}`;
}

function $sexpLoc(l: Loc): string {
  return `@${l.start.line}:${l.start.col}-${l.end.line}:${l.end.col}`;
}

function $sexpList<T>(xs: readonly T[], f: (x: T) => string): string {
  return "[" + xs.map(f).join(" ") + "]";
}

function $sexpNode(parts: readonly string[]): string {
  return parts.length === 1 ? parts[0]! : "(" + parts.join(" ") + ")";
}

function $sexpSyntaxError(e: SyntaxErrorInfo): string {
  return `{SyntaxError :loc ${$sexpLoc(e.loc)} :message ${$sexpStr(e.message)} :expected ${$sexpList(e.expected, $sexpStr)} :found ${$sexpStr(e.found)}}`;
}

// ---------------------------------------------------------------------------
// end of polypact runtime
// ---------------------------------------------------------------------------
