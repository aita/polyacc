// ---------------------------------------------------------------------------
// polypact runtime (TypeScript). Generated code; do not edit.
// Internal names start with `$`, which Pact identifiers cannot contain.
// ---------------------------------------------------------------------------

/** A source position. `offset` is an index into the text, a string; `line` / `col` are 1-based (`col` counts characters: code points). */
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
 * As a string, an error of the parser is `"line:col: message"`.
 */
export interface SyntaxErrorInfo {
  readonly tag: "SyntaxError";
  readonly loc: Loc;
  readonly message: string;
  readonly expected: readonly string[];
  readonly found: string;
  // #if locale
  /** The message for `messageIn`: its template and arguments */
  readonly $source?: string;
  // #end
}

/**
 * The plain object with a `toString` that is not one of its fields: `String(x)` is readable, and copies, JSON and
 * comparisons do not see it.
 */
function $shown<T extends object>(x: T, text: (x: T) => string): T {
  return Object.defineProperty(x, "toString", {
    value(this: T): string {
      return text(this);
    },
    enumerable: false,
    configurable: true,
    writable: true,
  });
}

const $showError = (e: SyntaxErrorInfo): string => `${e.loc.start}: ${e.message}`;
const $showReport = (r: Report): string => `${r.loc.start}: ${r.level}: ${r.message}`;

/** An error with a message that $text or $msg made. */
function $syntaxError(loc: Loc, message: string, expected: readonly string[], found: string): SyntaxErrorInfo {
  // #if locale
  return $shown<SyntaxErrorInfo>({ tag: "SyntaxError", loc, message: $render(message), expected, found, $source: message }, $showError);
  // #end
  // #if !locale
  return $shown<SyntaxErrorInfo>({ tag: "SyntaxError", loc, message, expected, found }, $showError);
  // #end
}

/** The message of an error as an argument of another. */
function $said(e: SyntaxErrorInfo | Report): string {
  // #if locale
  if (e.$source !== undefined) return e.$source;
  // #end
  return $text(e.message);
}

/** A template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0}. */
function $fill(template: string, args: readonly string[]): string {
  return template.replace(/\{(\{?)([0-9]+)\}/g, (all: string, quoted: string, k: string) => (quoted ? all.slice(1) : args[Number(k)] ?? all));
}

// #if locale
/**
 * Makes a message from its source, which keeps what messageIn translates apart from the rest: \1 t \3 is
 * the message t, \1 t \2 a \2 b \3 the template t with the arguments a and b, which are sources too. What is
 * outside of them is the same in all languages. \1 to \4 themselves are written as \4 and A to D.
 */
function $render(source: string, table?: ReadonlyMap<string, string>): string {
  const outer: string[][] = [];
  let parts = [""];
  // eslint-disable-next-line no-control-regex
  for (const x of source.split(/([\x01-\x03]|\x04.)/)) {
    if (x === "\x01") {
      outer.push(parts);
      parts = [""];
    } else if (x === "\x02") {
      parts.push("");
    } else if (x === "\x03") {
      const t = table?.get(parts[0]!) ?? parts[0]!;
      const text = parts.length > 1 ? $fill(t, parts.slice(1)) : t;
      parts = outer.pop()!;
      parts[parts.length - 1] += text;
    } else {
      parts[parts.length - 1] += x.startsWith("\x04") ? String.fromCharCode(x.charCodeAt(1) & 7) : x;
    }
  }
  return parts[0]!;
}

/**
 * The message of an error or a report in a language of `LOCALES`. What that does not translate stays
 * English.
 */
export function messageIn(e: SyntaxErrorInfo | Report | ParseError, locale: string): string {
  const table = $LOCALES.get(locale);
  if (!(e instanceof ParseError)) return $render($said(e), table);
  const all = [...e.errors, ...e.diagnostics.filter((r) => r.level === "error")];
  const first = all[0];
  if (first === undefined) return "";
  let m = $said(first);
  if (all.length === 2) m = $msg("{0} (and 1 more error)", m);
  if (all.length > 2) m = $msg("{0} (and {1} more errors)", m, String(all.length - 1));
  return `${first.loc.start}: ${$render(m, table)}`;
}

// #end
/** Text that is not translated, as an argument of $msg. */
function $quote(s: string): string {
  // #if locale
  // eslint-disable-next-line no-control-regex
  s = s.replace(/[\x01-\x04]/g, (c) => "\x04" + String.fromCharCode(c.charCodeAt(0) + 0x40));
  // #end
  return s;
}

/** A message or a name without arguments. */
function $text(s: string): string {
  // #if locale
  s = "\x01" + $quote(s) + "\x03";
  // #end
  return s;
}

/** A message: a template and its arguments, from $msg, $text and $quote. */
function $msg(template: string, ...args: string[]): string {
  // #if locale
  return "\x01" + [template, ...args].join("\x02") + "\x03";
  // #end
  // #if !locale
  return $fill(template, args);
  // #end
}

/**
 * Thrown by the parse functions if the input has errors. A parser goes on after an error to find the
 * others. `message` is the first error as `"line:col: text"`, and how many more there are.
 */
export class ParseError extends Error {
  /** The syntax errors, in input order. */
  readonly errors: readonly SyntaxErrorInfo[];
  /** What the start rule's `#[check]` function reported, warnings too, in order. */
  readonly diagnostics: readonly Report[];
  /**
   * The value beside the errors, undefined if there is none (see `hasValue`). There is one if only the `#[check]`
   * function found errors, or if the grammar says how to go on with a value (`error` rules, `#[repair]`).
   */
  readonly value: unknown;
  /** Whether there is a value. (`undefined` can be one: it is the `()` of the spec) */
  readonly hasValue: boolean;

  constructor(errors: readonly SyntaxErrorInfo[], diagnostics: readonly Report[] = [], value: unknown = undefined, hasValue: boolean = value !== undefined) {
    const reports = diagnostics.filter((r) => r.level === "error");
    const first = errors[0] ?? reports[0];
    const more = errors.length + reports.length - 1;
    const rest = more <= 0 ? "" : more === 1 ? " (and 1 more error)" : ` (and ${more} more errors)`;
    super(first === undefined ? "" : `${first.loc.start}: ${first.message}${rest}`);
    this.name = "ParseError";
    this.errors = errors;
    this.diagnostics = diagnostics;
    this.value = value;
    this.hasValue = hasValue;
  }
}

/** Thrown by extern implementations to report an error at the rule being reduced (or at the token, for a token conversion). */
export class ActionError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "ActionError";
  }
}

/**
 * An error raised by an action, located (not an Error: it never escapes the runtime). Its message is one
 * that $text or $msg made.
 */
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
 * diagnostic if one was given (else null), the message and where. As a string, it is `"line:col: level: message"`.
 */
export interface Report<D = unknown> {
  readonly level: Level;
  readonly diagnostic: D | null;
  readonly message: string;
  readonly loc: Loc;
  // #if locale
  /** The message for `messageIn`: its template and arguments */
  readonly $source?: string;
  // #end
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
    // #if locale
    this.out.push($shown<Report>({ level, diagnostic: d, message: $render(message), loc, $source: message }, $showReport));
    // #end
    // #if !locale
    this.out.push($shown<Report>({ level, diagnostic: d, message, loc }, $showReport));
    // #end
    return undefined;
  }
}

/** In place of a value that is not there: the phrase has a token made up to find more errors, or its action failed. */
const $VOID: unique symbol = Symbol("no value");

/** What the parser gives: the value, or $VOID, and the syntax errors. */
interface $Parsed {
  readonly value: unknown;
  readonly errors: readonly SyntaxErrorInfo[];
}

type $CheckFn<T> = (r: $Reporter, v: T) => void;

/** The reports of the check function f on v; an error raised in f (`fail`) is the last. */
function $runCheck<T, D>(f: $CheckFn<T>, v: T, levelOf: ((d: unknown) => Level | null) | null): readonly Report<D>[] {
  const r = new $Reporter(levelOf);
  try {
    f(r, v);
  } catch (e) {
    if (e instanceof $ActionError) {
      r.add("error", null, e.message, e.loc);
    } else if (e instanceof ActionError) {
      r.add("error", null, $text(e.message), NO_LOC);
    } else {
      throw e;
    }
  }
  return r.out as Report<D>[];
}

/** The value of a parse. Runs the check function on it, if there is one, and throws ParseError if there are errors. */
function $value<T>(r: $Parsed, reports: Report[] | undefined, check: $CheckFn<T> | null, levelOf: ((d: unknown) => Level | null) | null,
  // #if dialects
  first: readonly Report[] = [],
  // #end
): T {
  const none = r.value === $VOID;
  // #if !dialects
  const found = check === null || none ? [] : $runCheck<T, unknown>(check, r.value as T, levelOf);
  // #end
  // #if dialects
  const found = check === null || none ? first : [...first, ...$runCheck<T, unknown>(check, r.value as T, levelOf)];
  // #end
  if (reports !== undefined) {
    for (const x of found) reports.push(x);
  }
  if (r.errors.length > 0 || found.some((x) => x.level === "error")) {
    throw new ParseError(r.errors, found, none ? undefined : r.value, !none);
  }
  return r.value as T;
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
  let s = "(Map";
  for (const [k, v] of m.entries(cmp)) s += " (" + fk(k) + " " + fv(v) + ")";
  return s + ")";
}

// ---------------- Built-in functions ----------------

/** x as a 64-bit two's complement integer (the integer built-ins wrap around). */
function $i64(x: bigint): bigint {
  return BigInt.asIntN(64, x);
}

// `/` truncates and `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a
// shift count outside 0..63 are errors (reported at `loc`).
function $intDiv(a: bigint, b: bigint, loc: Loc): bigint {
  if (b === 0n) return $fail($text("division by zero"), loc);
  if (b === -1n && a === -0x8000000000000000n) return $fail($text("integer overflow in division"), loc);
  return a / b;
}

function $intRem(a: bigint, b: bigint, loc: Loc): bigint {
  if (b === 0n) return $fail($text("division by zero"), loc);
  return a % b;
}

function $intShl(a: bigint, b: bigint, loc: Loc): bigint {
  if (!(0n <= b && b < 64n)) return $fail($msg("shift count out of range: {0}", String(b)), loc);
  return BigInt.asIntN(64, a << b);
}

function $intShr(a: bigint, b: bigint, loc: Loc): bigint {
  if (!(0n <= b && b < 64n)) return $fail($msg("shift count out of range: {0}", String(b)), loc);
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

/** Put the next element of a comprehension in its array. */
function $push<T>(a: readonly T[], x: T): readonly T[] {
  (a as T[]).push(x);
  return a;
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

/** Quote a string like Python's repr() does for printable text (only ASCII control characters and lone surrogates are escaped). */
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
    } else if (c >= 0xd800 && c <= 0xdfff) {
      out += "\\u" + c.toString(16);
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
    throw new $ActionError($msg("parse_int: invalid integer {0}", $pyRepr(s)), loc);
  }
  const v = BigInt(s);
  if (v < $I64_MIN || v > $I64_MAX) {
    throw new $ActionError($msg("parse_int: integer out of range {0}", $pyRepr(s)), loc);
  }
  return v;
}

function $floatOfString(s: string, loc: Loc): number {
  if (!$FLOAT_RE.test(s)) {
    throw new $ActionError($msg("parse_float: invalid float {0}", $pyRepr(s)), loc);
  }
  return Number(s);
}

/** Whether a location is empty. (Tokens from outside may have only lines and columns, or only offsets.) */
function $isEmpty(l: Loc): boolean {
  const a = l.start, b = l.end;
  return a === b || (a.offset === b.offset && a.line === b.line && a.col === b.col);
}

/** The location of a right-hand side: from its first symbol that is not empty to its last one. */
function $covered(locs: readonly Loc[]): Loc {
  const end = locs[locs.length - 1]!.end;
  for (const l of locs) if (!$isEmpty(l)) return new Loc(l.start, end);
  return new Loc(end, end);
}

function $rangeLoc(locs: readonly Loc[], lo: number, hi: number, loc: Loc): Loc {
  if (lo < hi) {
    return $covered(locs.slice(lo, hi));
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
  //@if modes
  readonly modes: $Modes;
  //@end
  //@if contexts
  // The start states by context
  readonly starts: readonly number[];
  //@end
}

//@if modes
/** What the lexers of a spec with lexical contexts or named skips have besides. */
interface $Modes {
  //@if kept
  // The first kind of a kept skip
  readonly kinds: number;
  //@end
  //@if contexts
  // Of the codes in accept from specialFrom on: the kind, the code for convert, and what happens to the
  // lexical context (0: nothing, 1: leave it, 2 + c: enter context c)
  readonly specialFrom: number;
  readonly special: readonly (readonly [number, number, number])[];
  // What messages call the contexts ("" for main), and their start states by lexer
  readonly contexts: readonly string[];
  readonly starts: readonly (readonly number[])[];
  //@end
}

//@end
//@if kept
/** A piece of the input that a `skip` with a name matched. */
export interface SkippedText {
  readonly kind: number;
  readonly text: string;
  readonly loc: Loc;
}

/** What the skips with names matched, in input order. `before` and `after` look it up by the tokens around it. */
export class SkippedList implements Iterable<SkippedText> {
  #items: SkippedText[] = [];
  // For each, where the token before it ends and the one after it starts
  #gaps: [number, number][] = [];
  // The end of the last token, and how many of the gaps have both ends
  #end = 0;
  #closed = 0;

  get items(): readonly SkippedText[] {
    return this.#items;
  }

  [Symbol.iterator](): Iterator<SkippedText> {
    return this.#items[Symbol.iterator]();
  }

  /** What was skipped right before `loc`, the location of a token or phrase: since the token before it. */
  before(loc: Loc): readonly SkippedText[] {
    return this.#find(1, loc.start.offset);
  }

  /** What was skipped right after `loc`, the location of a token or phrase: up to the next token. */
  after(loc: Loc): readonly SkippedText[] {
    return this.#find(0, loc.end.offset);
  }

  #find(side: 0 | 1, offset: number): readonly SkippedText[] {
    let lo = 0;
    let hi = this.#gaps.length;
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (this.#gaps[mid]![side] < offset) lo = mid + 1;
      else hi = mid;
    }
    let end = lo;
    while (end < this.#gaps.length && this.#gaps[end]![side] === offset) end++;
    return this.#items.slice(lo, end);
  }

  /** @internal */
  $clear(): void {
    this.#items = [];
    this.#gaps = [];
    this.#end = this.#closed = 0;
  }

  /** @internal */
  $add(kind: number, text: string, loc: Loc): void {
    this.#items.push({ kind, text, loc });
    this.#gaps.push([this.#end, Infinity]);
  }

  /** For each token. @internal */
  $token(loc: Loc): void {
    for (; this.#closed < this.#gaps.length; this.#closed++) this.#gaps[this.#closed]![1] = loc.start.offset;
    this.#end = loc.end.offset;
  }
}

//@end
//@if contexts
/** Lexical contexts nested deeper than this are an error. */
const $MAX_CONTEXTS = 10000;

/** The error at the end of the input, if it is inside a context with a name: `stack` has the contexts that were entered, and where. */
function $unclosed(t: $LexTables, stack: readonly (readonly [number, Pos])[], end: Pos): Token | null {
  for (let i = stack.length - 1; i >= 0; i--) {
    const [c, at] = stack[i]!;
    if (c === 0) continue;
    const loc = new Loc(end, end);
    const info = $syntaxError(loc, $msg("end of input inside {0}, which begins at {1}", $text(t.modes.contexts[c]!), String(at)), [], "end of input");
    return { kind: 1, value: info, loc, text: "" };
  }
  return null;
}

//@end
/** The lexers of all configurations, which differ in the start state: the class of each byte, the transitions by class, the accept codes. */
//@if modes
function $loadLexers(r: $Reader, starts: readonly number[], convert: { readonly [k: number]: $Converter }, modes: $Modes): $LexTables[] {
  //@else
//@- function $loadLexers(r: $Reader, starts: readonly number[], convert: { readonly [k: number]: $Converter }): $LexTables[] {
  //@end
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
  //@if contexts
  return starts.map((start, i) => ({ rows, accept, start, convert: conv, modes, starts: modes.starts[i]! }));
  //@else
  //@if kept
  //@- return starts.map((start) => ({ rows, accept, start, convert: conv, modes }));
  //@else
  //@- return starts.map((start) => ({ rows, accept, start, convert: conv }));
  //@end
  //@end
}

/** The position of data[end], if pos is that of data[start]. Offsets count UTF-16 units, as strings do. */
function $advance(data: Uint8Array, pos: Pos, start: number, end: number): Pos {
  let offset = pos.offset + (end - start);
  let line = pos.line;
  let col = pos.col;
  for (let i = start; i < end; i++) {
    const b = data[i]!;
    if (b === 10) {
      line++;
      col = 1;
    } else if (b < 0x80) {
      col++;
    } else if (b < 0xc0) {
      offset--;
    } else {
      col++;
      // Four bytes, two units
      if (b >= 0xf0) offset++;
    }
  }
  return new Pos(offset, line, col);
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
//@if contexts
function $matchFar(far: $Far, t: $LexTables, first: number, data: Uint8Array, start: number): [number, number] {
  //@else
//@- function $matchFar(far: $Far, t: $LexTables, data: Uint8Array, start: number): [number, number] {
  //@end
  const n = data.length;
  //@if contexts
  let state = first;
  //@else
  //@- let state = t.start;
  //@end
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
//@if kept
function $lex(t: $LexTables, text: string, x: unknown, skipped: SkippedList | undefined): Token[] {
  skipped?.$clear();
  const kinds = t.modes.kinds;
  //@else
//@- function $lex(t: $LexTables, text: string, x: unknown): Token[] {
  //@end
  //@if contexts
  const { specialFrom, special } = t.modes;
  const stack: [number, Pos][] = [];
  let first = t.start;
  //@end
  //@if pieces
  // Of the kept skip that is being read: its kind (0: none), where it starts, and how many contexts are around it
  let piece = 0;
  let pieceStart = START_POS;
  let pieceDepth = 0;
  //@end
  const data = $utf8(text);
  const n = data.length;
  const rows = t.rows;
  const accept = t.accept;
  const out: Token[] = [];
  const far: $Far = { states: new Map(), end: 0 };
  let pos = START_POS;
  let next = 0;
  while (next < n) {
    const start = next;
    //@if contexts
    let state = first;
    //@else
    //@- let state = t.start;
    //@end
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
    //@if contexts
    if (i - start - lastLen > 2 * $FAR) [lastLen, lastAcc] = $matchFar(far, t, first, data, start);
    //@else
    //@- if (i - start - lastLen > 2 * $FAR) [lastLen, lastAcc] = $matchFar(far, t, data, start);
    //@end
    if (lastLen < 0) {
      // Lexical error: skip one character and hand an error token to the parser
      const b = data[start]!;
      next = Math.min(n, start + (b < 0xc0 ? 1 : b < 0xe0 ? 2 : b < 0xf0 ? 3 : 4));
      const end = $advance(data, pos, start, next);
      const ch = text.slice(pos.offset, end.offset);
      const loc = new Loc(pos, end);
      const info = $syntaxError(loc, $msg("unexpected character {0}", $pyRepr(ch)), [], $pyRepr(ch));
      out.push({ kind: 1, value: info, loc, text: ch });
      //@if kept
      skipped?.$token(loc);
      //@end
      pos = end;
      continue;
    }
    next = start + lastLen;
    const end = $advance(data, pos, start, next);
    //@if modes
    let kind = lastAcc;
    //@end
    //@if contexts
    if (kind >= specialFrom) {
      let step: number;
      [kind, lastAcc, step] = special[kind - specialFrom]!;
      //@if pieces
      if (kind >= kinds && step > 1) {
        piece = kind;
        pieceStart = pos;
        pieceDepth = stack.length;
      }
      //@end
      if (step === 1) {
        stack.pop();
      } else if (step > 1) {
        if (stack.length === $MAX_CONTEXTS) {
          // The rest of the input is not read
          const loc = new Loc(pos, end);
          const lexeme = text.slice(pos.offset, end.offset);
          const info = $syntaxError(loc, $msg("lexical contexts are nested too deeply (more than {0})", String($MAX_CONTEXTS)), [], $pyRepr(lexeme));
          out.push({ kind: 1, value: info, loc, text: lexeme });
          //@if kept
          skipped?.$token(loc);
          //@end
          stack.length = 0;
          pos = $advance(data, end, next, n);
          break;
        }
        stack.push([step - 2, pos]);
      }
      const top = stack.at(-1);
      first = top === undefined ? t.start : t.starts[top[0]]!;
      //@if pieces
      if (piece !== 0) {
        if (stack.length === pieceDepth) {
          skipped?.$add(piece, text.slice(pieceStart.offset, end.offset), new Loc(pieceStart, end));
          piece = 0;
        }
        pos = end;
        continue;
      }
      //@end
    }
    //@end
    //@if kept
    if (kind >= kinds) {
      skipped?.$add(kind, text.slice(pos.offset, end.offset), new Loc(pos, end));
      pos = end;
      continue;
    }
    //@end
    //@if modes
    if (kind > 1) {
      //@else
    //@- if (lastAcc > 1) {
      //@end
      const lexeme = text.slice(pos.offset, end.offset);
      const loc = new Loc(pos, end);
      //@if kept
      skipped?.$token(loc);
      //@end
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
            err = new $ActionError($text(e.message), loc);
          } else {
            throw e;
          }
          out.push({ kind: 1, value: $syntaxError(err.loc, err.message, [], $pyRepr(lexeme)), loc, text: lexeme });
          pos = end;
          continue;
        }
      }
      //@if modes
      out.push({ kind, value, loc, text: lexeme });
      //@else
      //@- out.push({ kind: lastAcc, value, loc, text: lexeme });
      //@end
    }
    pos = end;
  }
  //@if contexts
  const unclosed = $unclosed(t, stack, pos);
  if (unclosed !== null) out.push(unclosed);
  //@end
  //@if kept
  skipped?.$token(new Loc(pos, pos));
  //@end
  out.push({ kind: 0, value: null, loc: new Loc(pos, pos), text: "" });
  return out;
}

/** The token as the tables know it: one of a kind that they do not have is an error, as if the lexer had found it. */
function $known(t: $Tables, tok: Token): Token {
  const kind = tok.kind;
  if (kind >>> 0 === kind && kind < t.nTerms) return tok;
  return { kind: 1, value: $syntaxError(tok.loc, $msg("unknown token kind {0}", String(kind)), [], $pyRepr(tok.text)), loc: tok.loc, text: tok.text };
}

/** What gives the next token. After the last one it gives EOF. */
type $Source = () => Token;

function $source(t: $Tables, tokens: Iterable<Token>): $Source {
  const eof = (end: Pos): Token => ({ kind: 0, value: null, loc: new Loc(end, end), text: "" });
  if (Array.isArray(tokens)) {
    const a = tokens as readonly Token[];
    let i = 0;
    return () => {
      const tok = a[i++];
      return tok === undefined ? eof((a.at(-1)?.loc ?? NO_LOC).end) : $known(t, tok);
    };
  }
  const it = tokens[Symbol.iterator]();
  let end = NO_LOC.end;
  return () => {
    const r = it.next();
    if (r.done) return eof(end);
    end = r.value.loc.end;
    return $known(t, r.value);
  };
}

// ---------------- Parsing (checkpoint style) ----------------

//@fx
/** What actions and guards get: the externs, and the states of the handlers, which operations change. */
interface $Cx {
  readonly x: unknown;
  readonly s: { -readonly [K in keyof $States]: $States[K] };
}

type $GuardFn = (kind: number, v: unknown, loc: Loc, x: $Cx) => boolean;
//@plain
//- type $Cx = unknown;
//@end

type $ActionFn = (v: readonly unknown[], l: readonly Loc[], loc: Loc, x: $Cx) => unknown;

/** A production: left-hand side, right-hand side length, action. */
// The left-hand side, the length of the right-hand side, the action, and for the limit of the depth of the values: 1 if
// the production adds a level, or 0, then the symbols of whose values it is the largest depth. null: it is that of
// the symbol if there is only one, else it cannot grow with the input and counts as 0
type $Prod = readonly [number, number, $ActionFn, readonly number[] | null];

/** What repairs and recovery need. */
interface $Repairs {
  // Empty with #[glr]: for each terminal, -1 if a repair never inserts it, -2 if it has no value, -3 if
  // it has one, which a repair with a value cannot make up, else the production computing its value
  // (#[missing]); and the nonterminals a repair may insert, with the production computing their value
  readonly repairTerms: readonly number[];
  readonly repairNts: readonly (readonly [number, number])[];
  // #[repair]: whether to try a repair with a value
  readonly repair: boolean;
  // Whether a rule has the error symbol
  readonly recovers: boolean;
  // For each terminal: 1 an opening bracket, -1 a closing one, 0 none
  readonly brackets: readonly number[];
  //@fx
  // How a token is read ($readStep): for each terminal with guarded occurrences, its column in the rows,
  // plus 1; the number of columns; the steps; each hidden terminal, which stands for a guarded
  // occurrence, and the terminal of its token
  readonly bases: readonly number[];
  readonly width: number;
  readonly steps: readonly number[];
  readonly hidden: readonly (readonly [number, number])[];
  readonly guard: $GuardFn;
  //@end
}

/** Shared by every configuration: the productions and the names of the symbols. */
interface $Shared extends $Repairs {
  readonly prods: readonly $Prod[];
  readonly termNames: readonly string[];
  readonly ntNames: readonly string[];
  readonly prodLhs: readonly string[];
  readonly prodRhs: readonly (readonly string[])[];
  readonly prefer: readonly boolean[];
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
  // state expects starts in cats, what was just read, +close / -close for bracket states, and for an
  // opening bracket the category in cats of what can come before the closing one
  readonly errExpects: $Nums;
  readonly errCtx: readonly string[];
  readonly errBracket: $Nums;
  readonly errInside: $Nums;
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
  //@fx
  // For each state and column of a terminal with guarded occurrences, where the step starts, or 0
  readonly reads: $Nums;
  //@end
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

//@fx
/**
 * What comes first when a token of terminal kind is the lookahead in state s. 0: it is plain. Else a place
 * in t.steps: a 0 and the production of a reduction, or the number of guards to try and for each twice its
 * hidden terminal, plus 1 if it must be shown first that the stack can take it.
 */
function $readStep(t: $Tables, s: number, kind: number): number {
  const base = t.bases[kind] ?? 0;
  return base === 0 ? 0 : t.reads[s * t.width + base - 1]!;
}

/** The terminals that a token may be read as: its own, then the hidden ones. */
function $readings(t: $Tables, kind: number): number[] {
  return [kind, ...t.hidden.filter((x) => x[1] === kind).map((x) => x[0])];
}

/**
 * The terminals of kinds that a message or a list of expected tokens names: a hidden one adds nothing where
 * its token is expected too, and several may have the same name.
 */
function $named(t: $Tables, kinds: readonly number[]): number[] {
  const named: number[] = [];
  for (const k of kinds) {
    const base = t.hidden.find((x) => x[0] === k)?.[1];
    if ((base === undefined || !kinds.includes(base)) && !named.some((x) => t.termNames[x] === t.termNames[k])) named.push(k);
  }
  return named;
}

//@end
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

function $loadShared(r: $Reader, strs: readonly string[], fns: readonly $ActionFn[], repairs: $Repairs): $Shared {
  const lhs = r.nums();
  const lens = r.nums();
  const prefer = Array.from(r.nums(), (b) => b !== 0);
  // Where the entry of each production is in the pool, plus 1 (0: it has none): whether it adds a level, the number
  // of symbols and the symbols
  const at = r.nums();
  const pool = r.nums();
  const nestings = Array.from(at, (k) => (k === 0 ? null : [pool[k - 1]!, ...pool.subarray(k + 1, k + 1 + pool[k]!)]));
  const prods = fns.map((f, p): $Prod => [lhs[p]!, lens[p]!, f, nestings[p]!]);
  const termNames = r.strs(strs);
  const ntNames = r.strs(strs);
  const prodLhs = r.strs(strs);
  const rhs = r.strs(strs);
  let end = 0;
  const prodRhs = Array.from(lens, (n) => rhs.slice(end, (end += n)));
  return {
    prods, termNames, ntNames, prodLhs, prodRhs, prefer, ...repairs,
    actCols: r.nums(), actCodes: r.nums(), gotoCols: r.nums(), gotoCodes: r.nums(),
    kernelPtr: r.nums(), items: r.nums(),
    errExpects: r.nums(), errCtx: r.strs(strs), errBracket: r.nums(), errInside: r.nums(), cats: r.nums(), catNames: r.strs(strs),
  };
}

/** The tables of a configuration. */
function $loadTables(r: $Reader, reducing: number, sh: $Shared): $Tables {
  const nTerms = sh.termNames.length;
  const states = {
    actBase: r.nums(), actDefault: r.nums(), gotoBase: r.nums(), stateKernel: r.nums(), stateError: r.nums(),
    //@fx
    reads: r.nums(),
    //@end
  };
  // Groups of a state, a terminal, the number of codes and the codes
  const more = r.nums();
  const extra = new Map<number, readonly number[]>();
  for (let i = 0; i < more.length; i += 3 + more[i + 2]!) {
    extra.set(more[i]! * nTerms + more[i + 1]!, Array.from(more.subarray(i + 3, i + 3 + more[i + 2]!)));
  }
  return { ...sh, ...states, reducing, nTerms, extra };
}

/**
 * How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each level,
 * and stacks are small in some threads.
 */
const $MAX_DEPTH = 1000;

function $nestedTooDeep(max: number, loc: Loc): $ActionError {
  return new $ActionError($msg("nested too deeply: more than {0} levels", String(max)), loc);
}

class $Frame {
  readonly state: number;
  // $VOID if there is none
  readonly value: unknown;
  readonly loc: Loc;
  readonly below: $Frame | null;
  /** How deep the value is nested, if that is known to matter */
  readonly depth: number;
  //@fx
  // The states of the handlers after the step that made the frame (null in a trial)
  readonly states: $States | null;

  constructor(state: number, value: unknown, loc: Loc, below: $Frame | null, depth = 0, states: $States | null = null) {
    this.states = states;
  //@plain
  //-
  //- constructor(state: number, value: unknown, loc: Loc, below: $Frame | null, depth = 0) {
  //@end
    this.depth = depth;
    this.state = state;
    this.value = value;
    this.loc = loc;
    this.below = below;
  }
}

/** Number of tokens that must be shifted after an error before a new error is reported (as in yacc). */
const $ERR_SHIFTS = 3;

/** How many errors a parse finds before it stops, unless the caller says so. */
const $MAX_ERRORS = 100;

/** Recorded errors, newest first. `count`: how many there are. */
type $ErrList = { readonly head: SyntaxErrorInfo; readonly count: number; readonly rest: $ErrList } | null;

function $addErr(rest: $ErrList, head: SyntaxErrorInfo): $ErrList {
  return { head, count: $errCount(rest) + 1, rest };
}

function $errCount(e: $ErrList): number {
  return e === null ? 0 : e.count;
}

function $errsList(e: $ErrList): SyntaxErrorInfo[] {
  const out: SyntaxErrorInfo[] = [];
  for (; e !== null; e = e.rest) out.push(e.head);
  return out.reverse();
}

/** One stack entry: the LR state, the grammar symbol it was entered on, its value and location. */
export interface StackElement {
  readonly state: number;
  readonly symbol: string;
  readonly value: unknown;
  readonly loc: Loc;
}

/** An LR(0) item: production number and dot position. `String(item)` prints `expr -> "(" . expr ")"`. */
export class LrItem {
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
  /** The brackets opened in the tokens that recovery dropped since the error symbol was shifted */
  readonly $nest: number;
  readonly $errors: $ErrList;
  readonly $maxDepth: number;
  //@fx
  /** The states of the handlers. */
  readonly states: Readonly<$States>;
  /** The terminal as which the lookahead is read (-1: that is not decided yet) */
  readonly $read: number;
  /**
   * The parser before the first reduction that it made only because guarded readings of the lookahead make
   * it: if the token turns out to be plain, the error is about this state
   */
  readonly $before: Env | null;

  constructor(
    t: $Tables, top: $Frame, la: Token | null, x: unknown, errShifts: number, nest: number, errors: $ErrList, maxDepth: number,
    states: Readonly<$States>, read: number, before: Env | null,
  ) {
    this.states = states;
    this.$read = read;
    this.$before = before;
  //@plain
  //-
  //- constructor(t: $Tables, top: $Frame, la: Token | null, x: unknown, errShifts: number, nest: number, errors: $ErrList, maxDepth: number) {
  //@end
    this.$maxDepth = maxDepth;
    this.$t = t;
    this.$top = top;
    this.$la = la;
    this.$x = x;
    this.$errShifts = errShifts;
    this.$nest = nest;
    this.$errors = errors;
  }

  $with(top: $Frame, la: Token | null, errShifts: number, nest: number, errors: $ErrList): Env {
    //@fx
    return new Env(this.$t, top, la, this.$x, errShifts, nest, errors, this.$maxDepth, this.states, this.$read, this.$before);
    //@plain
    //- return new Env(this.$t, top, la, this.$x, errShifts, nest, errors, this.$maxDepth);
    //@end
  }

  /** With one more frame, on below, which is a part of the stack */
  $push(state: number, value: unknown, loc: Loc, below: $Frame | null, depth = 0): Env {
    //@fx
    const top = new $Frame(state, value, loc, below, depth, this.states);
    //@plain
    //- const top = new $Frame(state, value, loc, below, depth);
    //@end
    return this.$with(top, this.$la, this.$errShifts, this.$nest, this.$errors);
  }

  /** With top as the stack */
  $unread(top: $Frame): Env {
    //@fx
    // It has the states of that frame, and nothing is decided about the lookahead: what has been dropped
    // from the stack has no effects
    return new Env(this.$t, top, this.$la, this.$x, this.$errShifts, this.$nest, this.$errors, this.$maxDepth, top.states!, -1, null);
    //@plain
    //- return this.$with(top, this.$la, this.$errShifts, this.$nest, this.$errors);
    //@end
  }
  //@fx

  $reading(states: Readonly<$States>, read: number, before: Env | null): Env {
    return new Env(this.$t, this.$top, this.$la, this.$x, this.$errShifts, this.$nest, this.$errors, this.$maxDepth, states, read, before);
  }

  /** What a step's actions and guards get */
  $host(): $Cx {
    return { x: this.$x, s: { ...this.states } };
  }
  //@end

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
    //@fx
    return $named(this.$t, $expected(this)).map((k) => this.$t.termNames[k]!);
    //@plain
    //- return $expected(this).map((k) => this.$t.termNames[k]!);
    //@end
  }

  /**
   * Whether feeding terminal kind next leads to at least one shift (or accept). True also if that is
   * not known after 1000 reductions.
   //@fx
   * Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits.
   //@end
   */
  acceptable(kind: number): boolean {
    //@fx
    return kind >>> 0 === kind && kind < this.$t.nTerms && $readings(this.$t, kind).some((k) => $feed(this.$t, this.$top, k) !== null);
    //@plain
    //- return kind >>> 0 === kind && kind < this.$t.nTerms && $feed(this.$t, this.$top, kind) !== null;
    //@end
  }

  /** Top of the stack, or null if the stack holds only the start state. */
  top(): StackElement | null {
    const f = this.$top;
    if (f.below === null) return null;
    return { state: f.state, symbol: $symbol(this.$t, f.state), value: f.value, loc: f.loc };
  }

  /** This state with the top stack entry removed, or null if the stack holds only the start state. */
  pop(): Env | null {
    const below = this.$top.below;
    if (below === null) return null;
    return this.$unread(below);
  }

  /** Stack entries from bottom to top (the start state is not included). */
  stack(): StackElement[] {
    const out: StackElement[] = [];
    for (let f = this.$top; f.below !== null; f = f.below) {
      out.push({ state: f.state, symbol: $symbol(this.$t, f.state), value: f.value, loc: f.loc });
    }
    return out.reverse();
  }

  /** Kernel LR(0) items of a state (the current state by default). */
  items(state?: number): LrItem[] {
    const t = this.$t;
    const s = state ?? this.$top.state;
    const out: LrItem[] = [];
    const k = t.stateKernel[s]!;
    for (let i = t.kernelPtr[k]!; i < t.kernelPtr[k + 1]!; i++) {
      const p = t.items[2 * i]!;
      out.push(new LrItem(p, t.items[2 * i + 1]!, t.prodLhs[p]!, t.prodRhs[p]!));
    }
    return out;
  }

  /** A production as a completed item (the dot at the end), e.g. that of AboutToReduce. */
  production(production: number): LrItem {
    const rhs = this.$t.prodRhs[production]!;
    return new LrItem(production, rhs.length, this.$t.prodLhs[production]!, rhs);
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

  /** This parser with another limit of how deep values may be nested, as the option `maxDepth`. */
  withMaxDepth(maxDepth: number): InputNeeded<T> {
    const e = this.env;
    const max = maxDepth > 0 ? maxDepth : $MAX_DEPTH;
    //@fx
    return new InputNeeded(new Env(e.$t, e.$top, e.$la, e.$x, e.$errShifts, e.$nest, e.$errors, max, e.states, e.$read, e.$before));
    //@plain
    //- return new InputNeeded(new Env(e.$t, e.$top, e.$la, e.$x, e.$errShifts, e.$nest, e.$errors, max));
    //@end
  }

  /** Feed the next token. */
  offer(token: Token): Checkpoint<T> {
    const e = this.env;
    let errs = e.$errors;
    token = $known(e.$t, token);
    if (token.kind === 1) {
      // An error token from the lexer has already been diagnosed: record it as is
      errs = $addErr(errs, $tokenError(token));
    }
    const next = e.$with(e.$top, token, e.$errShifts, e.$nest, errs);
    //@fx
    return $decide(next.$reading(e.states, -1, null)) as Checkpoint<T>;
    //@plain
    //- return $decide(next) as Checkpoint<T>;
    //@end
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
      return new HandlingError<T>(this.env, info, info, this.production, false);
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
  /** The production whose action failed, or -1 */
  readonly $failed: number;
  /** The lookahead is a lexer error token: consume it rather than keep it */
  readonly $consume: boolean;
  declare readonly $value?: T;

  constructor(env: Env, error: SyntaxErrorInfo | null, info: SyntaxErrorInfo, failed: number, consume: boolean) {
    this.env = env;
    this.error = error;
    this.$info = info;
    this.$failed = failed;
    this.$consume = consume;
  }

  resume(): Checkpoint<T> {
    const env = $leave(this);
    return (env !== null ? $decide(env) : $recover(this)) as Checkpoint<T>;
  }
}

/** The input was accepted. */
export class Accepted<T> {
  readonly kind = "Accepted";
  readonly value: T;
  readonly errors: readonly SyntaxErrorInfo[];
  //@fx
  /** The states of the handlers at the end. */
  readonly states: Readonly<$States>;

  constructor(value: T, errors: readonly SyntaxErrorInfo[], states: Readonly<$States>) {
    this.states = states;
  //@plain
  //-
  //- constructor(value: T, errors: readonly SyntaxErrorInfo[]) {
  //@end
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
  if (e instanceof ActionError) return new $ActionError($text(e.message), loc);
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

function $start<T>(t: $Tables, state: number, x: $Cx): InputNeeded<T> {
  //@fx
  const s = { ...x.s };
  return new InputNeeded<T>(new Env(t, new $Frame(state, null, NO_LOC, null, 0, s), null, x.x, 0, 0, null, $MAX_DEPTH, s, -1, null));
  //@plain
  //- return new InputNeeded<T>(new Env(t, new $Frame(state, null, NO_LOC, null), null, x, 0, 0, null, $MAX_DEPTH));
  //@end
}

function $tokenError(tok: Token): SyntaxErrorInfo {
  const v = tok.value as { tag?: unknown } | null;
  if (v !== null && typeof v === "object" && v.tag === "SyntaxError") return v as SyntaxErrorInfo;
  return $syntaxError(tok.loc, $text("invalid token"), [], $pyRepr(tok.text));
}

//@fx
/** Offer a token that a repair makes up: it is plain, whatever its guards say. */
function $offerPlain(env: Env, tok: Token): $Cp {
  return $decide(env.$with(env.$top, tok, env.$errShifts, env.$nest, env.$errors).$reading(env.states, tok.kind, null));
}

/**
 * Decide how to read the lookahead: by the first guard that is true, or plainly. The parser after that, or a
 * checkpoint if something else comes first: a reduction, which the token causes whichever way it is read,
 * or the error of a guard.
 */
function $read(env: Env, la: Token): Env | AboutToReduce<unknown> | HandlingError<unknown> {
  if (env.$read >= 0) return env;
  const t = env.$t;
  const s = env.$top.state;
  const at = $readStep(t, s, la.kind);
  if (at === 0) return env.$reading(env.states, la.kind, env.$before);
  const n = t.steps[at]!;
  if (n === 0) {
    const first = env.$before === null && $act(t, s, la.kind) === $NONE;
    return new AboutToReduce(first ? env.$reading(env.states, -1, env) : env, t.steps[at + 1]!);
  }
  const x = env.$host();
  for (let i = at + 1; i <= at + n; i++) {
    const k = t.steps[i]! >> 1;
    if ((t.steps[i]! & 1) === 1 && $feed(t, env.$top, k, -1) === null) continue;
    try {
      if (t.guard(k, la.value, la.loc, x)) return env.$reading(x.s, k, env.$before);
    } catch (e) {
      const ae = $asActionError(e, la.loc);
      const info = $syntaxError(ae.loc, ae.message, [], "");
      return new HandlingError(env, info, info, -1, false);
    }
  }
  return env.$reading(x.s, la.kind, env.$before);
}

//@end
function $decide(env: Env): $Cp {
  const la = env.$la;
  const t = env.$t;
  // Right after a recovery the token is read first: if the action fails, that token is discarded, so
  // recovery comes to an end
  if (env.$top.state >= t.reducing && (la !== null || env.$errShifts < $ERR_SHIFTS)) {
    return new AboutToReduce(env, t.actDefault[env.$top.state]!);
  }
  if (la === null) return new InputNeeded(env);
  //@fx
  const r = $read(env, la);
  if (!(r instanceof Env)) return r;
  env = r;
  const code = $act(t, env.$top.state, env.$read);
  //@plain
  //- const code = $act(t, env.$top.state, la.kind);
  //@end
  if (code === $NONE) {
    if (la.kind === 1) return new HandlingError(env, null, $tokenError(la), -1, true);
    const info = $syntaxErrorOf(env);
    if (env.$errShifts === 0) return new HandlingError(env, info, info, -1, false);
    // Suppressed: the error symbol keeps carrying the most recently reported error
    const last = env.$errors !== null ? env.$errors.head : info;
    return new HandlingError(env, null, last, -1, false);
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
    const after = env.$push(code, value, la.loc, env.$top);
    return new Shifting(env, after.$with(after.$top, null, n, env.$nest, env.$errors));
  }
  //@fx
  if (code === -1) return new Accepted(env.$top.value, env.errors, env.states);
  //@plain
  //- if (code === -1) return new Accepted(env.$top.value, env.errors);
  //@end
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

/** Whether terminal kind is in the category that starts at at in cats. */
function $inCategory(t: $Tables, at: number, kind: number): boolean {
  for (let i = 0; i < t.cats[at + 1]!; i++) if (t.cats[at + 2 + i] === kind) return true;
  return false;
}

/**
 * Recovery drops tokens until one fits, but not past the end of what has the error:
 * - if the token closes the brackets around it, what has the error goes, and the parser continues inside
 *   the brackets without it;
 * - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
 *   the token outside of them, after an error symbol in place of what has the brackets if it takes one there.
 *
 * Null if this is not so.
 */
function $leave(h: HandlingError<unknown>): Env | null {
  const e = h.env;
  const t = e.$t;
  const la = e.$la;
  if (la === null || h.$consume || h.error !== null || e.$errShifts !== $ERR_SHIFTS || e.$nest > 0) return null;
  const kind = la.kind;
  const closes = t.brackets[kind] === -1;
  if (!closes && !t.recovers) return null;
  const budget: $Budget = { left: $TRIAL_STEPS };
  const closed: number[] = [];
  // Whether the parser is outside of the brackets around the error
  let left = false;
  let { start, end } = e.$top.loc;
  for (let top = e.$top.below; top !== null && budget.left > 0; top = top.below) {
    budget.left--;
    if (closes && $repairStep(t, top, kind, budget)[0] !== 2) return e.$unread(top);
    if (closes || left) {
      const code = $act(t, top.state, 1);
      if (code !== $NONE && code >= 0 && $repairStep(t, new $Frame(code, null, NO_LOC, top), kind, budget)[0] !== 2) {
        return e.$unread(top).$push(code, h.$info, new Loc(start, end), top);
      }
    }
    const r = t.stateError[top.state]!;
    const b = t.errBracket[r]!;
    if (b < 0) closed.push(-b);
    else if (b > 0 && closed[closed.length - 1] === b) closed.pop();
    else if (b > 0) {
      if (closed.length > 0 || !t.recovers || b === kind || $inCategory(t, t.errInside[r]!, kind)) return null;
      left = true;
    }
    if (top.loc.start.offset < start.offset) start = top.loc.start;
    if (top.loc.end.offset > end.offset) end = top.loc.end;
  }
  return null;
}

/**
 * yacc-style recovery: pop to a state that can shift error, then shift it. The location of the shifted
 * error symbol spans the popped entries and the lookahead. The lookahead is discarded when no token
 * has been shifted since the last recovery. Before anything is popped, states that can only reduce
 * are reduced (default reductions), so phrases completed just before the error are kept. If no state can
 * shift error, the result is the errors so far.
 */
function $tryRecover(h: HandlingError<unknown>): Shifting<unknown> | { readonly kind: "failed"; readonly errors: $ErrList } {
  const e = h.env;
  const t = e.$t;
  let errors = e.$errors;
  if (h.error !== null) errors = $addErr(errors, h.error);
  let lo: Pos | null = null;
  let hi: Pos | null = null;
  const cover = (loc: Loc): void => {
    if (lo === null || loc.start.offset < lo.offset) lo = loc.start;
    if (hi === null || loc.end.offset > hi.offset) hi = loc.end;
  };
  let top = e.$top;
  for (let i = h.$failed < 0 ? 0 : t.prods[h.$failed]![1]; i > 0; i--) {
    cover(top.loc);
    top = top.below!;
  }
  let la = e.$la;
  let nest = 0;
  if (la !== null) {
    cover(la.loc);
    if (h.$consume) {
      la = null;
    } else if (e.$errShifts === $ERR_SHIFTS) {
      // Recovery just happened and this token still does not fit: discard it
      if (la.kind === 0) return { kind: "failed", errors };
      nest = Math.max(e.$nest + t.brackets[la.kind]!, 0);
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
        top = $reduce(e.$unread(top), red).$top;
      } catch (ex) {
        const ae = $asActionError(ex, NO_LOC);
        errors = $addErr(errors, $syntaxError(ae.loc, ae.message, [], ""));
        for (let i = 0; i < t.prods[red]![1]; i++) {
          cover(top.loc);
          top = top.below!;
        }
        popped = true;
      }
      continue;
    }
    if (top.below === null) return { kind: "failed", errors };
    cover(top.loc);
    top = top.below;
    popped = true;
  }
  const loc = lo !== null && hi !== null ? new Loc(lo, hi) : new Loc(top.loc.end, top.loc.end);
  const after = e.$unread(top).$push(code, h.$info, loc, top);
  return new Shifting(e, after.$with(after.$top, la, $ERR_SHIFTS, nest, errors));
}

function $recover(h: HandlingError<unknown>): $Cp {
  const r = $tryRecover(h);
  if (r.kind !== "failed") return r;
  const errs = $errsList(r.errors);
  return new Rejected(new ParseError([errs[0] ?? h.$info]), errs);
}

/** The depth of the value that a production makes, of those of its symbols, which begin at base. */
function $depth(nesting: readonly number[] | null, n: number, depths: readonly number[], base: number): number {
  if (nesting === null) return n === 1 ? depths[base]! : 0;
  let depth = 0;
  for (let i = 1; i < nesting.length; i++) {
    const d = depths[base + nesting[i]!]!;
    if (d > depth) depth = d;
  }
  return depth + nesting[0]!;
}

function $reduce(env: Env, prod: number): Env {
  const t = env.$t;
  let f = env.$top;
  const [lhs, n, fn, nesting] = t.prods[prod]!;
  if (fn === $mFirst && n === 1) {
    // The production renames its one symbol: the value and location stay
    const below = f.below!;
    return env.$push($goto(t, below.state, lhs), f.value, f.loc, below, f.depth);
  }
  const vals: unknown[] = new Array(n);
  const locs: Loc[] = new Array(n);
  const depths: number[] = new Array(n);
  let none = false;
  for (let i = n - 1; i >= 0; i--) {
    if (f.value === $VOID) none = true;
    vals[i] = f.value;
    locs[i] = f.loc;
    depths[i] = f.depth;
    f = f.below!;
  }
  const loc = n > 0 ? $covered(locs) : new Loc(f.loc.end, f.loc.end);
  // The action does not run without the values
  let value: unknown = $VOID;
  let depth = 0;
  if (!none) {
    depth = $depth(nesting, n, depths, 0);
    if (depth > env.$maxDepth) throw $nestedTooDeep(env.$maxDepth, loc);
    //@fx
    const x = env.$host();
    //@plain
    //- const x = env.$x;
    //@end
    try {
      value = fn(vals, locs, loc, x);
    } catch (e) {
      throw $asActionError(e, loc);
    }
    //@fx
    env = env.$reading(x.s, env.$read, env.$before);
    //@end
  }
  return env.$push($goto(t, f.state, lhs), value, loc, f, depth);
}

/** The parser after a reduction whose action failed: it goes on without the value. */
function $reduceVoid(h: HandlingError<unknown>): Env {
  //@fx
  const e = h.env.$reading(h.env.$top.states!, h.env.$read, h.env.$before);
  //@plain
  //- const e = h.env;
  //@end
  const t = e.$t;
  const [lhs, n] = t.prods[h.$failed]!;
  let f = e.$top;
  const end = f.loc.end;
  let start = end;
  for (let i = 0; i < n; i++) {
    start = f.loc.start;
    f = f.below!;
  }
  const after = e.$push($goto(t, f.state, lhs), $VOID, new Loc(start, end), f);
  return h.error !== null ? after.$with(after.$top, e.$la, e.$errShifts, e.$nest, $addErr(e.$errors, h.error)) : after;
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
function $feed(t: $Tables, top: $Frame, kind: number, most = $TRIAL_STEPS): $Frame | null {
  for (let steps = 0; ; steps++) {
    const code = $act(t, top.state, kind);
    if (code === $NONE) return null;
    if (code === -1) return top;
    if (code >= 0) return new $Frame(code, null, top.loc, top);
    if (steps === most) return top;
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
 * that is a single category. A category stands for its terminals only if all of them are in kinds; the
 * others are named if they are in named.
 */
function $describe(t: $Tables, at: readonly number[], kinds: readonly number[], named: readonly number[]): [string, boolean] {
  const names: string[] = [];
  let left = kinds;
  let rest = named;
  const list = at.flatMap((s) => {
    const i = t.errExpects[t.stateError[s]!]!;
    return Array.from({ length: t.cats[i]! }, (_, j) => t.cats[i + 1 + j]!);
  });
  for (const c of list) {
    const terms = Array.from({ length: t.cats[c + 1]! }, (_, j) => t.cats[c + 2 + j]!);
    if (!terms.every((k) => kinds.includes(k)) || !terms.some((k) => left.includes(k))) continue;
    left = left.filter((k) => !terms.includes(k));
    rest = rest.filter((k) => !terms.includes(k));
    const name = t.catNames[t.cats[c]!]!;
    if (!names.includes(name)) names.push(name);
  }
  const single = names.length === 1 && rest.length === 0;
  names.push(...rest.map((k) => t.termNames[k]!));
  if (names.length === 0 || names.length > $MAX_ALTERNATIVES) return ["", false];
  let desc = $text(names[0]!);
  for (let i = 1; i < names.length; i++) {
    desc = $msg(i + 1 < names.length ? "{0}, {1}" : "{0} or {1}", desc, $text(names[i]!));
  }
  return [desc, single];
}

/** The message about a token where desc ("": too much to say) is expected after ctx. */
function $unexpected(desc: string, ctx: string, found: string): string {
  ctx = $quote(ctx);
  if (!desc) return ctx ? $msg("unexpected {0} after {1}", found, ctx) : $msg("unexpected {0}", found);
  return ctx ? $msg("expected {0} after {1}, found {2}", desc, ctx, found) : $msg("expected {0}, found {1}", desc, found);
}

function $syntaxErrorOf(env: Env): SyntaxErrorInfo {
  //@fx
  env = env.$before ?? env;
  //@end
  const la = env.$la!;
  const t = env.$t;
  const s = env.$top.state;
  const found = la.kind === 0 ? "end of input" : t.termNames[la.kind]!;
  const kinds = $expected(env);
  //@fx
  const named = $named(t, kinds);
  //@plain
  //- const named = kinds;
  //@end
  // Tokens whose insertion would let the parser take the lookahead
  const fits: number[] = [];
  for (const k of kinds) {
    const f = k > 1 ? $feed(t, env.$top, k) : null;
    if (f !== null && $feed(t, f, la.kind) !== null) fits.push(k);
  }
  const [desc, single] = $describe(t, [s], kinds, named);
  const r = t.stateError[s]!;
  let msg: string;
  if (single || fits.length !== 1) {
    msg = $unexpected(desc, t.errCtx[r]!, $text(found));
  } else if (la.kind === 0) {
    msg = $msg("expected {0} at end of input", $text(t.termNames[fits[0]!]!));
  } else {
    msg = $msg("expected {0} before {1}", $text(t.termNames[fits[0]!]!), $text(found));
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
          msg = $msg("{0}; {1} at {2} has no matching {3}", msg, $text($symbol(t, fr.state)), `${p.line}:${p.col}`, $text(t.termNames[b]!));
        }
        break;
      }
      if (pending.pop() !== b) break;
    }
  }
  return $syntaxError(la.loc, msg, named.map((k) => t.termNames[k]!), found);
}

//@fx
/** The result of the fast loop: the value, or that there is an error. */
type $FastResult = { readonly ok: true; readonly value: unknown } | { readonly ok: false };

/** Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack. */
function $shiftable(t: $Tables, states: readonly number[], kind: number): boolean {
  // The stack is the first n of states, then more
  let n = states.length;
  const more: number[] = [];
  for (;;) {
    const code = $act(t, more.at(-1) ?? states[n - 1]!, kind);
    if (code === $NONE || code >= -1) return code !== $NONE;
    const [lhs, len] = t.prods[-code - 2]!;
    const above = Math.min(len, more.length);
    more.length -= above;
    n -= len - above;
    more.push($goto(t, more.at(-1) ?? states[n - 1]!, lhs));
  }
}

/** The parsing loop without checkpoints: a mutable stack, no intermediate objects. It stops at the first error. */
//@plain
//- /** The result of the fast loop: the value, or the checkpoint at the first error (and a lexer error token still to offer). */
//- type $FastResult = { readonly ok: true; readonly value: unknown } | { readonly ok: false; readonly cp: $Cp; readonly tok: Token | null };
//-
//- /**
//-  * The parsing loop without checkpoints: a mutable stack, no intermediate objects. At the first error
//-  * it returns the checkpoint the checkpoint API would have reached there, so recovery and messages are
//-  * unchanged. For an error token from the lexer the checkpoint is InputNeeded and the token is returned.
//-  */
//@end
function $fast(t: $Tables, state: number, next: () => Token, maxDepth: number, x: $Cx): $FastResult {
  const actBase = t.actBase;
  const actCols = t.actCols;
  const actCodes = t.actCodes;
  const gotoBase = t.gotoBase;
  const gotoCodes = t.gotoCodes;
  const prods = t.prods;
  const nProds = prods.length;
  const states: number[] = [state];
  const values: unknown[] = [null];
  const depths: number[] = [0];
  const locs: Loc[] = [NO_LOC];
  const reducing = t.reducing;
  // The next token, once it is read
  let tok: Token | null = null;
  //@fx
  // The terminal as which it is read (-1: that is not decided yet)
  let kind = -1;
  const steps = t.steps;
  //@end
  for (;;) {
    let p: number;
    if (state >= reducing) {
      p = t.actDefault[state]!;
    } else {
      if (tok === null) {
        tok = next();
        if (tok.kind === 1) {
          //@fx
          return { ok: false };
          //@plain
          //- return { ok: false, cp: new InputNeeded($envOf(t, states, values, locs, null, depths, maxDepth, x)), tok };
          //@end
        }
        //@fx
        kind = -1;
        //@end
      }
      //@fx
      // The production that every reading reduces by (-1: none)
      let early = -1;
      if (kind < 0) {
        const at = $readStep(t, state, tok.kind);
        const n = at === 0 ? 0 : steps[at]!;
        if (at > 0 && n === 0) {
          early = steps[at + 1]!;
        } else {
          kind = tok.kind;
          for (let i = at + 1; i <= at + n; i++) {
            const k = steps[i]! >> 1;
            if ((steps[i]! & 1) === 1 && !$shiftable(t, states, k)) continue;
            try {
              if (t.guard(k, tok.value, tok.loc, x)) {
                kind = k;
                break;
              }
            } catch (e) {
              $asActionError(e, NO_LOC);
              return { ok: false };
            }
          }
        }
      }
      let code: number;
      if (early >= 0) {
        code = -early - 2;
      } else {
        const ai = actBase[state]! + kind;
        if (actCols[ai] !== kind) return { ok: false };
        code = actCodes[ai]!;
      }
      //@plain
      //- const kind = tok.kind;
      //- const ai = actBase[state]! + kind;
      //- if (actCols[ai] !== kind) {
      //-   return { ok: false, cp: $decide($envOf(t, states, values, locs, tok, depths, maxDepth, x)), tok: null };
      //- }
      //- const code = actCodes[ai]!;
      //@end
      if (code >= 0) {
        state = code;
        states.push(code);
        values.push(tok.value);
        locs.push(tok.loc);
        depths.push(0);
        tok = null;
        continue;
      }
      if (code === -1) {
        return { ok: true, value: values[values.length - 1] };
      }
      p = -code - 2;
      if (p === nProds) p = t.actDefault[state]!;
    }
    const [lhs, n, fn, nesting] = prods[p]!;
    if (fn === $mFirst && n === 1) {
      // The production renames its one symbol: the value and location stay
      state = gotoCodes[gotoBase[states[states.length - 2]!]! + lhs]!;
      states[states.length - 1] = state;
      continue;
    }
    const depth = $depth(nesting, n, depths, states.length - n);
    //@plain
    //- let sts: number[];
    //@end
    let vals: unknown[];
    let ls: Loc[];
    let loc: Loc;
    if (n > 0) {
      const m = states.length - n;
      //@fx
      states.length = m;
      //@plain
      //- sts = states.splice(m, n);
      //@end
      vals = values.splice(m, n);
      ls = locs.splice(m, n);
      loc = n === 1 ? ls[0]! : $covered(ls);
    } else {
      //@plain
      //- sts = [];
      //@end
      vals = [];
      ls = [];
      const end = locs[locs.length - 1]!.end;
      loc = new Loc(end, end);
    }
    let value: unknown;
    try {
      if (depth > maxDepth) throw $nestedTooDeep(maxDepth, loc);
      value = fn(vals, ls, loc, x);
    } catch (e) {
      const ae = $asActionError(e, loc);
      //@fx
      void ae;
      return { ok: false };
      //@plain
      //- const info = $syntaxError(ae.loc, ae.message, [], "");
      //- const env = $envOf(t, states.concat(sts), values.concat(vals), locs.concat(ls), tok, depths, maxDepth, x);
      //- return { ok: false, cp: new HandlingError(env, info, info, p, false), tok: null };
      //@end
    }
    state = gotoCodes[gotoBase[states[states.length - 1]!]! + lhs]!;
    states.push(state);
    values.push(value);
    locs.push(loc);
    if (n !== 1) depths.length = states.length;
    depths[states.length - 1] = depth;
  }
}

//@plain
//- /** The persistent Env of a mutable stack. */
//- function $envOf(t: $Tables, states: readonly number[], values: readonly unknown[], locs: readonly Loc[], la: Token | null, depths: readonly number[], maxDepth: number, x: $Cx): Env {
//-   let f: $Frame | null = null;
//-   for (let i = 0; i < states.length; i++) f = new $Frame(states[i]!, values[i], locs[i]!, f, depths[i]);
//-   return new Env(t, f!, la, x, 0, 0, null, maxDepth);
//- }
//-
//@end
/** A nonterminal a repair inserts: pushed onto the stack with its #[missing] value. */
interface $Insert {
  readonly nt: number;
  readonly value: unknown;
  readonly loc: Loc;
}

/** The errors if there are max of them, else null. */
function $full(cp: $Cp, max: number): SyntaxErrorInfo[] | null {
  if (cp.kind === "Accepted" || cp.kind === "Rejected") return null;
  const env = cp.kind === "Shifting" ? cp.after : cp.env;
  const last = cp.kind === "HandlingError" ? cp.error : null;
  if ($errCount(env.$errors) + (last !== null ? 1 : 0) < max) return null;
  const out = $errsList(env.$errors);
  if (last !== null) out.push(last);
  return out.slice(0, max);
}

/** Parse, and go on after errors, up to max of them (0: the default). */
function $run(t: $Tables, state: number, tokens: Iterable<Token>, max: number, maxDepth: number, x: $Cx): $Parsed {
  //@fx
  // In the fast loop there is one version of the states of the handlers, the current one. To go on after an
  // error takes those there were at every frame of the stack, so the parse starts again, with the loop that
  // keeps them. (Actions are pure.)
  const all = Array.isArray(tokens) ? tokens : [...tokens];
  const start = $start<unknown>(t, state, x).withMaxDepth(maxDepth);
  const r = $fast(t, state, $source(t, all), maxDepth > 0 ? maxDepth : $MAX_DEPTH, x);
  if (r.ok) return { value: r.value, errors: [] };
  return $goOn(t, start, $source(t, all), max > 0 ? max : $MAX_ERRORS);
  //@plain
  //- const src = $source(t, tokens);
  //- const r = $fast(t, state, src, maxDepth > 0 ? maxDepth : $MAX_DEPTH, x);
  //- if (r.ok) return { value: r.value, errors: [] };
  //- const cp = r.tok !== null ? (r.cp as InputNeeded<unknown>).offer(r.tok) : r.cp;
  //- return $goOn(t, cp, src, max > 0 ? max : $MAX_ERRORS);
  //@end
}

/**
 * The rest of a parse, from the first error on.
 *
 * With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is tried
 * first. If neither helps, the parser still goes on to find more errors, but there is no value then: it
 * leaves out a token of a lexical error, does without the value of an action that failed, and makes up
 * tokens where one is missing. Actions run only where all their values are there.
 */
function $goOn(t: $Tables, cp: $Cp, next: $Source, max: number): $Parsed {
  // Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
  const pending: (Token | $Insert)[] = [];
  const buf: Token[] = [];
  // The token after a repair is not repaired again: an action may fail there, and the parser would
  // find the same repair for ever. So this counts the tokens offered since the last repair.
  let since = 2;
  // The token being shifted is made up
  let made = false;
  // There is no value at the end
  let lost = false;
  for (;;) {
    const full = $full(cp, max);
    if (full !== null) return { value: $VOID, errors: full };
    switch (cp.kind) {
      case "InputNeeded": {
        const e = cp.env;
        const sym = pending.shift();
        if (sym === undefined) {
          since++;
          cp = cp.offer(buf.shift() ?? next());
        } else if ("nt" in sym) {
          // If an action failed since the repair, the stack may be another one, where the nonterminal has no place
          const to = $goto(t, e.$top.state, sym.nt);
          if (to < 0) break;
          cp = $decide(e.$push(to, sym.value, sym.loc, e.$top));
        } else {
          made = lost;
          //@fx
          cp = $offerPlain(e, sym);
          //@plain
          //- cp = cp.offer(sym);
          //@end
        }
        break;
      }
      case "Shifting":
        if (made) {
          made = false;
          const e: Env = cp.after;
          cp = $decide(e.$push(e.$top.state, $VOID, e.$top.loc, e.$top.below));
        } else {
          cp = cp.resume();
        }
        break;
      case "AboutToReduce":
        cp = cp.resume();
        break;
      case "HandlingError": {
        const h: HandlingError<unknown> = cp;
        const may = !h.$consume && since >= 2 && pending.length === 0 && $unfit(h.env);
        const repaired = may && t.repair ? $tryRepair(h, true, pending, buf, next) : null;
        if (repaired !== null) {
          since = 0;
          cp = new InputNeeded(repaired);
          break;
        }
        const closed = $leave(h);
        if (closed !== null) {
          cp = $decide(closed);
          break;
        }
        if (t.recovers) {
          const r = $tryRecover(h);
          if (r.kind !== "failed") {
            cp = r;
            break;
          }
        }
        lost = true;
        if (h.$consume) {
          // Without the token. What follows from that is not reported for some tokens
          const e = h.env;
          cp = new InputNeeded(e.$with(e.$top, null, $ERR_SHIFTS, e.$nest, e.$errors));
        } else if (h.$failed >= 0) {
          cp = $decide($reduceVoid(h));
        } else {
          const env = may ? $tryRepair(h, false, pending, buf, next) : null;
          if (env !== null) {
            since = 0;
            cp = new InputNeeded(env);
          } else {
            cp = $recover(h);
          }
        }
        break;
      }
      case "Accepted":
        return { value: lost ? $VOID : cp.value, errors: cp.errors.slice(0, max) };
      case "Rejected":
        return { value: $VOID, errors: cp.errors.slice(0, max) };
    }
  }
}

// ---------------- Repairs ----------------
//
// At a syntax error, look for the cheapest edit at the error point: delete some of the next tokens, then
// insert symbols, so that the parser takes the next $REPAIR_CHECK tokens (or accepts the input). Costs 1 to
// $REPAIR_COST are tried in turn, and for each the number of deletions from 0 up; insertions are enumerated
// depth-first in symbol order (nonterminals with #[missing] first, then terminals, each by number). Of the
// repairs of the smallest cost, the one with which the parser gets furthest in the next $REPAIR_TOKENS
// tokens is taken, or else the first. A repair whose value is kept (#[repair]) inserts only what has no
// value or a #[missing] one. The search stops after $REPAIR_BUDGET shifts and reductions, which are only
// simulated, so every language stops at the same point and finds the same repair.

const $REPAIR_COST = 3;
const $REPAIR_CHECK = 3;
const $REPAIR_TOKENS = 12;
const $REPAIR_BUDGET = 4000;

interface $Budget {
  left: number;
}

/** Feed a terminal on states only: [0, frame] after a shift, [1, frame] on accept, [2, frame] on an error or without a budget. */
function $repairStep(t: $Tables, top: $Frame, kind: number, budget: $Budget): [number, $Frame] {
  for (;;) {
    budget.left--;
    const code = $act(t, top.state, kind);
    if (code === $NONE || budget.left < 0) return [2, top];
    if (code === -1) return [1, top];
    if (code >= 0) return [0, new $Frame(code, null, NO_LOC, top)];
    const [lhs, n] = t.prods[-code - 2]!;
    let f = top;
    for (let i = 0; i < n; i++) f = f.below!;
    top = new $Frame($goto(t, f.state, lhs), null, NO_LOC, f);
  }
}

/** What a repair may insert: a terminal k as k, a nonterminal n as -n - 1. keep: its value is kept. */
function $repairCands(t: $Tables, keep: boolean): number[] {
  const cands: number[] = keep ? t.repairNts.map(([n]) => -n - 1) : [];
  for (let k = 2; k < t.repairTerms.length; k++) {
    if (t.repairTerms[k] !== -1 && !(keep && t.repairTerms[k] === -3)) cands.push(k);
  }
  return cands;
}

/** The stacks that a repair is tried on, of which a T is one end: one stack, or with #[glr] all that are alive. Nothing but states. */
interface $Trial<T> {
  /** Feed a terminal: [0, end] after a shift, [1, end] on accept, [2, end] on an error or without a budget. */
  step(top: T, kind: number, budget: $Budget): [number, T];
  /** Push a nonterminal. Null if it has no place there. */
  goto(top: T, nt: number): T | null;
}

function $lrTrial(t: $Tables): $Trial<$Frame> {
  return {
    step: (top, kind, budget) => $repairStep(t, top, kind, budget),
    goto: (top, nt) => {
      const to = $goto(t, top.state, nt);
      return to < 0 ? null : new $Frame(to, null, NO_LOC, top);
    },
  };
}

/**
 * The repair at the error: [number of tokens deleted, symbols inserted, as in $repairCands], or null.
 * toks are the erroneous token and the ones after it.
 */
function $repairSearch<T>(t: $Tables, keep: boolean, stacks: $Trial<T>, top: T, toks: readonly Token[]): [number, number[]] | null {
  const cands = $repairCands(t, keep);
  const budget: $Budget = { left: $REPAIR_BUDGET };
  // The best repair so far, and the token that it gets to
  let best: [number, number[]] | null = null;
  let far = -1;
  //@fx
  // The token that the parser gets to from token i, if a token is taken in any reading
  const reach = (top: T, i: number): number => {
    let end = i;
    if (i === toks.length) return end;
    for (const k of $readings(t, toks[i]!.kind)) {
      const [st, next] = stacks.step(top, k, budget);
      if (st !== 2) end = Math.max(end, st === 1 ? toks.length : reach(next, i + 1));
      if (end === toks.length) break;
    }
    return end;
  };
  //@end
  // Look at a repair. True if none can be better
  const check = (top: T, d: number, seq: readonly number[]): boolean => {
    //@fx
    const i = reach(top, d);
    //@plain
    //- let i = d;
    //- while (i < toks.length) {
    //-   const [st, next] = stacks.step(top, toks[i]!.kind, budget);
    //-   if (st === 2) break;
    //-   top = next;
    //-   i = st === 1 ? toks.length : i + 1;
    //- }
    //@end
    if (i >= Math.min(toks.length, d + $REPAIR_CHECK) && i > far) {
      best = [d, [...seq]];
      far = i;
    }
    return i === toks.length;
  };
  // True if the search is over
  const dfs = (top: T, n: number, seq: number[], d: number): boolean => {
    if (n === 0) return check(top, d, seq);
    for (const c of cands) {
      if (budget.left <= 0) return true;
      let next: T;
      if (c >= 0) {
        const [st, to] = stacks.step(top, c, budget);
        if (st !== 0) continue;
        next = to;
      } else {
        budget.left--;
        const to = stacks.goto(top, -c - 1);
        if (to === null) continue;
        next = to;
      }
      seq.push(c);
      if (dfs(next, n - 1, seq, d)) return true;
      seq.pop();
    }
    return false;
  };
  for (let cost = 1; cost <= $REPAIR_COST && best === null; cost++) {
    for (let d = 0; d <= cost; d++) {
      if (d > 0 && (d >= toks.length || toks[d - 1]!.kind === 0)) break;
      if (dfs(top, cost - d, [], d)) return best;
    }
  }
  return best;
}

/**
 * Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
 * input repairs.
 */
function $unfit(env: Env): boolean {
  const s = env.$top.state;
  //@fx
  return env.$la !== null && s < env.$t.reducing && env.$read >= 0 && $act(env.$t, s, env.$read) === $NONE;
  //@plain
  //- return env.$la !== null && s < env.$t.reducing && $act(env.$t, s, env.$la.kind) === $NONE;
  //@end
}

/** Repair the error of h if possible: record it and drop the lookahead, see $applyRepair. The parser then needs input. */
function $tryRepair(h: HandlingError<unknown>, keep: boolean, pending: (Token | $Insert)[], buf: Token[], next: () => Token): Env | null {
  const e = h.env;
  const t = e.$t;
  //@fx
  const x = e.$host();
  //@plain
  //- const x = e.$x;
  //@end
  const how = $applyRepair(t, keep, $lrTrial(t), e.$top, e.$la!, pending, buf, next, x);
  if (how === null) return null;
  const errors = h.error === null ? e.$errors : $addErr(e.$errors, $repaired(h.error, keep, how));
  return e.$unread(e.$top).$with(e.$top, null, e.$errShifts, e.$nest, errors);
}

function $repaired(e: SyntaxErrorInfo, keep: boolean, how: string): SyntaxErrorInfo {
  return keep ? $syntaxError(e.loc, $msg("{0} (repaired by {1})", $said(e), how), e.expected, e.found) : e;
}

/**
 * Look for a repair before the token la. If there is one, drop the deleted tokens (la and the first ones
 * of buf, which holds tokens read ahead), queue the inserted symbols in pending, and say what it does.
 * Null if there is no repair. The tokens looked at end at the end of input or before a lexer error token.
 * keep: the value is kept; if not, the inserted symbols have none.
 */
function $applyRepair<T>(
  t: $Tables,
  keep: boolean,
  stacks: $Trial<T>,
  top: T,
  la: Token,
  pending: (Token | $Insert)[],
  buf: Token[],
  next: () => Token,
  x: $Cx,
): string | null {
  const toks: Token[] = [la];
  while (toks.length < $REPAIR_TOKENS && toks[toks.length - 1]!.kind !== 0) {
    const k = toks.length - 1;
    if (k === buf.length) buf.push(next());
    if (buf[k]!.kind === 1) break;
    toks.push(buf[k]!);
  }
  const found = $repairSearch(t, keep, stacks, top, toks);
  if (found === null) return null;
  const [d, seq] = found;
  const at = toks[d]!.loc.start;
  const loc = new Loc(at, at);
  const inserted: (Token | $Insert)[] = [];
  try {
    for (const c of seq) {
      if (c >= 0) {
        const code = t.repairTerms[c]!;
        const v = code < 0 || !keep ? null : t.prods[code]![2]([], [], loc, x);
        inserted.push({ kind: c, value: v, loc, text: "" });
      } else {
        const p = t.repairNts.find(([n]) => n === -c - 1)![1];
        inserted.push({ nt: -c - 1, value: t.prods[p]![2]([], [], loc, x), loc });
      }
    }
  } catch (ex) {
    if (ex instanceof $ActionError || ex instanceof ActionError) return null;
    throw ex;
  }
  const names = seq.map((c) => $text(c >= 0 ? t.termNames[c]! : t.ntNames[-c - 1]!));
  const deleted = toks.slice(0, d).map((tok) => $text(tok.kind !== 0 ? t.termNames[tok.kind]! : "end of input"));
  // The deleted tokens: the lookahead and the first d - 1 read-ahead tokens
  if (d > 0) {
    buf.splice(0, d - 1);
  } else {
    buf.unshift(la);
  }
  pending.push(...inserted);
  if (deleted.length === 0) return $msg("inserting {0}", names.join(" "));
  if (names.length === 0) return $msg("deleting {0}", deleted.join(" "));
  return $msg("replacing {0} with {1}", deleted.join(" "), names.join(" "));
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
  /** There is no value: it has a token made up to find more errors, or its action failed */
  void: boolean = false;
  value: unknown = null;
  /** Of the value */
  depth: number = 0;
  loc: Loc = NO_LOC;

  constructor(num: number, state: number, to: $GNode, leaf: Token | null, derivs: $GDeriv[]) {
    this.num = num;
    this.state = state;
    this.to = to;
    this.leaf = leaf;
    this.derivs = derivs;
  }
}

/** Reductions so far, how many there may be, and the number of edges */
interface $GWork {
  done: number;
  max: number;
  num: number;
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
  // each token, besides those that a symbol was pushed on for, which have no such edge.)
  const find = (node: $GNode, k: number): void => {
    if (k === 0 || (node.edges.length > 0 && node.edges[0]!.leaf !== null)) return;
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

/**
 * Make every reduction that terminal kind allows on the stacks that end in the nodes live. These and the
 * nodes the reductions lead to, or null if there are too many.
 */
function $glrReduce(t: $Tables, live: readonly $GNode[], kind: number, work: $GWork): $GNode[] | null {
  const frontier = [...live];
  const { at, end } = live[0]!;
  const queue: [$GNode, number, $GEdge | null, number][] = [];
  const empty: $GEdge[] = [];
  for (const n of live) {
    for (const code of $glrActions(t, n.state, kind)) {
      if (code <= -2) queue.push([n, -code - 2, null, work.num]);
    }
  }
  for (let qi = 0; qi < queue.length; qi++) {
    const [n, p, via, bound] = queue[qi]!;
    const [lhs, size] = t.prods[p]!;
    const paths = $glrPaths(n, size, via, bound, empty, work);
    if (work.done > work.max) return null;
    for (const [pred, kids] of paths) {
      const s2 = $goto(t, pred.state, lhs);
      const d: $GDeriv = { prod: p, kids, end: pred.end };
      // Not one of live: if a repair inserted a nonterminal, that is a phrase of its own
      let i = live.length;
      while (i < frontier.length && frontier[i]!.state !== s2) i++;
      if (i === frontier.length) {
        const m = new $GNode(s2, end, at);
        const e = new $GEdge(work.num++, s2, pred, null, [d]);
        m.add(e);
        if (pred.at === at) empty.push(e);
        frontier.push(m);
        for (const code of $glrActions(t, s2, kind)) {
          if (code <= -2) queue.push([m, -code - 2, null, work.num]);
        }
        continue;
      }
      const m = frontier[i]!;
      const old = m.edgeTo(pred);
      if (old !== undefined) {
        // Another reading of the same symbol over the same input
        old.derivs.push(d);
        continue;
      }
      const e = new $GEdge(work.num++, s2, pred, null, [d]);
      m.add(e);
      // Paths through the new edge may allow reductions already done elsewhere: from its node, and
      // from those that readings of nothing lead there from
      for (const y of empty.length > 0 ? frontier : [m]) {
        for (const code of $glrActions(t, y.state, kind)) {
          if (code <= -2 && t.prods[-code - 2]![1] > 0) queue.push([y, -code - 2, e, work.num]);
        }
      }
      if (pred.at === at) empty.push(e);
    }
  }
  return frontier;
}

/** Push a symbol on the stacks that end in n: to its state in to, or into a new node there. */
function $glrPush(to: $GNode[], n: $GNode, state: number, tok: Token, work: $GWork): void {
  let m = to.find((y) => y.state === state);
  if (m === undefined) {
    m = new $GNode(state, tok.loc.end, n.at + 1);
    to.push(m);
  }
  m.add(new $GEdge(work.num++, state, n, tok, []));
}

/** The nodes after a terminal: none if no stack takes it. */
function $glrShift(t: $Tables, frontier: readonly $GNode[], tok: Token, work: $GWork): $GNode[] {
  const to: $GNode[] = [];
  for (const n of frontier) {
    for (const code of $glrActions(t, n.state, tok.kind)) {
      if (code >= 0) $glrPush(to, n, code, tok, work);
    }
  }
  return to;
}

/** The nodes after a nonterminal, whose value is in tok. */
function $glrInsert(t: $Tables, frontier: readonly $GNode[], nt: number, tok: Token, work: $GWork): $GNode[] {
  const to: $GNode[] = [];
  for (const n of frontier) {
    const state = $goto(t, n.state, nt);
    if (state >= 0) $glrPush(to, n, state, tok, work);
  }
  return to;
}

/**
 * The stacks for a repair: the nodes they end in. What is added to the graph for this leads to its nodes,
 * but nothing there leads to it.
 */
function $glrTrial(t: $Tables, num: number): $Trial<$GNode[]> {
  const work: $GWork = { done: 0, max: 0, num };
  const tok = (kind: number): Token => ({ kind, value: null, loc: NO_LOC, text: "" });
  return {
    step: (top, kind, budget) => {
      budget.left--;
      if (budget.left < 0) return [2, top];
      work.done = 0;
      work.max = budget.left;
      const nodes = $glrReduce(t, top, kind, work);
      budget.left -= work.done;
      if (nodes === null) return [2, top];
      if (nodes.some((n) => $glrActions(t, n.state, kind).includes(-1))) return [1, nodes];
      const to = $glrShift(t, nodes, tok(kind), work);
      return [to.length > 0 ? 0 : 2, to];
    },
    goto: (top, nt) => {
      const to = $glrInsert(t, top, nt, tok(0), work);
      return to.length > 0 ? to : null;
    },
  };
}

/** Whether a stack that ends in one of the nodes live takes terminal kind. Null if this takes more reductions than there may be. */
function $glrTakes(t: $Tables, live: readonly $GNode[], kind: number, work: $GWork): boolean | null {
  const nodes = $glrReduce(t, live, kind, work);
  return nodes && nodes.some((n) => $glrActions(t, n.state, kind).some((code) => code >= -1));
}

/**
 * live: the nodes of the frontier before the reductions that the token caused. What they take is
 * expected. What was just read is that of the first stack that died.
 */
function $glrSyntaxError(t: $Tables, frontier: readonly $GNode[], live: readonly $GNode[], tok: Token, num: number): SyntaxErrorInfo {
  const kind = tok.kind;
  let dead = frontier.filter((n) => $glrActions(t, n.state, kind).length === 0);
  if (dead.length === 0) dead = [...frontier];
  const r = t.stateError[dead[0]!.state]!;
  const found = kind === 0 ? "end of input" : t.termNames[kind]!;
  const kinds: number[] = [];
  for (let k = 0; k < t.nTerms; k++) {
    if (k !== 1 && $glrTakes(t, live, k, { done: 0, max: $TRIAL_STEPS, num }) !== false) kinds.push(k);
  }
  const [desc] = $describe(t, [dead[0]!, ...frontier].map((n) => n.state), kinds, kinds);
  return $syntaxError(tok.loc, $unexpected(desc, t.errCtx[r]!, $text(found)), kinds.map((k) => t.termNames[k]!), found);
}

/** The input an edge covers, following its first reading (for ambiguity reports). */
function $glrSpan(e: $GEdge): Loc {
  let last = e;
  while (last.leaf === null && last.derivs[0]!.kids.length > 0) last = last.derivs[0]!.kids[last.derivs[0]!.kids.length - 1]!;
  const end = last.leaf !== null ? last.leaf.loc.end : last.derivs[0]!.end;
  // The first token that is not empty
  const todo = [e];
  for (;;) {
    const at = todo.pop();
    if (at === undefined) return new Loc(end, end);
    if (at.leaf === null) {
      const kids = at.derivs[0]!.kids;
      for (let k = kids.length - 1; k >= 0; k--) todo.push(kids[k]!);
    } else if (!$isEmpty(at.leaf.loc)) {
      return new Loc(at.leaf.loc.start, end);
    }
  }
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

/** Gets what the chosen readings are made of: the tokens (true) and productions (false). */
type $Seen = (token: boolean, i: number, loc: Loc) => void;

/**
 * Run the actions of the chosen readings, children first and left to right (as an LR parser would). What
 * has no value because of an error is void, and so is what it is a part of, whose action does not run. The
 * value ($VOID: none); errors gets the errors, up to max. If only what the readings are
 * made of is asked for (seen), that an action fails is no error.
 */
function $glrEval(t: $Tables, root: $GEdge, errors: SyntaxErrorInfo[], max: number, maxDepth: number, x: $Cx, seen: $Seen | null): unknown {
  // After a syntax error, only the input as repaired may be ambiguous: the first reading does
  const first = errors.length > 0;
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
      seen?.(true, e.leaf.kind, e.loc);
      continue;
    }
    const d = e.best!;
    let info: SyntaxErrorInfo | null = null;
    if (e.ties > 1 && !first) {
      e.loc = $glrSpan(e);
      const name = t.ntNames[t.prods[d.prod]![0]];
      info = $syntaxError(e.loc, $msg("ambiguous input: {0} ways to read this as {1}", String(e.ties), $text(name!)), [], "");
    } else {
      const pending = d.kids.filter((k) => !k.done);
      if (pending.length > 0) {
        stack.push(...pending.reverse());
        continue;
      }
      const locs = d.kids.map((k) => k.loc);
      e.loc = locs.length > 0 ? $covered(locs) : new Loc(d.end, d.end);
      seen?.(false, d.prod, e.loc);
      if (d.kids.some((k) => k.void)) {
        e.void = true;
      } else {
        const vals = d.kids.map((k) => k.value);
        try {
          const [, , fn, nesting] = t.prods[d.prod]!;
          e.depth = $depth(nesting, d.kids.length, d.kids.map((k) => k.depth), 0);
          if (e.depth > maxDepth) throw $nestedTooDeep(maxDepth, e.loc);
          e.value = fn(vals, locs, e.loc, x);
        } catch (ex) {
          const ae = $asActionError(ex, e.loc);
          if (seen === null) info = $syntaxError(ae.loc, ae.message, [], "");
          e.void = true;
          e.depth = 0;
        }
      }
    }
    if (info !== null) {
      e.void = true;
      e.depth = 0;
      errors.push(info);
      if (errors.length >= max) return $VOID;
    }
    e.done = true;
    stack.pop();
  }
  return root.void ? $VOID : root.value;
}

/** The GLR parser between two tokens */
class $Glr {
  readonly t: $Tables;
  readonly work: $GWork = { done: 0, max: 0, num: 0 };
  /**
   * The nodes that the stacks end in after each symbol that was pushed. Nothing changes them, so the parser
   * can go back to any of them.
   */
  readonly history: $GNode[][];
  /** For places in it, what errorPlace found from there */
  readonly errorPlaces: (number | undefined)[] = [];
  /** As in Env */
  errShifts: number = 0;
  nest: number = 0;
  /** Repairs, as in $goOn */
  readonly pending: (Token | $Insert)[] = [];
  readonly buf: Token[] = [];

  constructor(t: $Tables, state: number) {
    this.t = t;
    this.history = [[new $GNode(state, NO_LOC.end, 0)]];
  }

  /**
   * The last place where a stack takes the error symbol, and which is not within brackets that were closed
   * since, or -1. What is found is kept for the places that were looked at, so each is looked at once.
   */
  errorPlace(): number {
    const known = this.errorPlaces;
    const seen: number[] = [];
    let found = -1;
    for (let i = this.history.length - 1; i >= 0; i--) {
      if (known[i] !== undefined) {
        found = known[i]!;
        break;
      }
      seen.push(i);
      if ($glrTakes(this.t, this.history[i]!, 1, this.limited())) {
        found = i;
        break;
      }
      // Past the brackets that end here
      let closed = Math.min(this.bracket(i), 0);
      while (closed < 0 && i > 0) closed += this.bracket(--i);
    }
    for (const i of seen) known[i] = found;
    return found;
  }

  /** Whether a stack takes the error symbol at the place, and then terminal kind, as $glrTakes */
  private takesAfterError(place: number, kind: number, work: $GWork): boolean | null {
    work.done++;
    const nodes = $glrReduce(this.t, this.history[place]!, 1, work);
    if (nodes === null) return null;
    const next = $glrShift(this.t, nodes, { kind: 1, value: null, loc: NO_LOC, text: "" }, work);
    return next.length > 0 && $glrTakes(this.t, next, kind, work);
  }

  /**
   * Where the parser goes on if the token ends what has the error, as $leave: the place, and whether the
   * error symbol comes first there.
   */
  leavePlace(kind: number): [number, boolean] | null {
    const t = this.t;
    const closes = t.brackets[kind] === -1;
    if (!closes && !t.recovers) return null;
    const work = this.limited();
    let closed = 0;
    let left = false;
    for (let i = this.history.length - 1; i >= 0; i--) {
      if (closed === 0 && closes) {
        const takes = $glrTakes(t, this.history[i]!, kind, work);
        if (takes === null) return null;
        if (takes) return [i, false];
      }
      if (closed === 0 && (closes || left) && i + 1 < this.history.length) {
        const takes = this.takesAfterError(i, kind, work);
        if (takes === null) return null;
        if (takes) return [i, true];
      }
      if (++work.done > work.max) return null;
      closed += this.bracket(i);
      if (closed > 0) {
        const r = t.stateError[this.history[i]![0]!.state]!;
        if (!t.recovers || t.errBracket[r] === kind || $inCategory(t, t.errInside[r]!, kind)) return null;
        closed = 0;
        left = true;
      }
    }
    return null;
  }

  /** For what is only tried */
  private limited(): $GWork {
    return { done: 0, max: $TRIAL_STEPS, num: this.work.num };
  }

  /** 1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0 */
  private bracket(place: number): number {
    return Math.sign(this.t.errBracket[this.t.stateError[this.history[place]![0]!.state]!]!);
  }

  back(place: number): void {
    this.history.length = place + 1;
    if (this.errorPlaces.length > place + 1) this.errorPlaces.length = place + 1;
  }

  /**
   * Go back to the last place that takes the error symbol, and shift it instead of what was read since and,
   * if it is discarded, the token. As $tryRecover.
   */
  recover(tok: Token, info: SyntaxErrorInfo): boolean {
    // Recovery just happened and this token still does not fit: discard it
    const again = tok.kind !== 1 && this.errShifts === $ERR_SHIFTS;
    if (again && tok.kind === 0) return false;
    const place = this.errorPlace();
    if (place < 0) return false;
    this.nest = again ? Math.max(this.nest + this.t.brackets[tok.kind]!, 0) : 0;
    this.shiftError(place, tok.loc, info);
    this.errShifts = $ERR_SHIFTS;
    if (!again && tok.kind !== 1) this.buf.unshift(tok);
    return true;
  }

  /** Go back to the place, and shift the error symbol instead of what was read since and what is at last. */
  shiftError(place: number, last: Loc, info: SyntaxErrorInfo): void {
    const start = place + 1 < this.history.length ? this.history[place + 1]![0]!.edges[0]!.leaf!.loc.start : last.start;
    this.back(place);
    const work: $GWork = { done: 0, max: Infinity, num: this.work.num };
    const nodes = $glrReduce(this.t, this.history[place]!, 1, work)!;
    this.history.push($glrShift(this.t, nodes, { kind: 1, value: info, loc: new Loc(start, last.end), text: "" }, work));
    this.work.num = work.num;
  }
}

/**
 * Parse with a GSS, and go on after errors as $goOn, up to max of them. limit: reductions per token. (0: the
 * default for both.)
 */
function $glrRun(t: $Tables, state: number, tokens: Iterable<Token>, max: number, limit: number, maxDepth: number, x: $Cx, seen: $Seen | null = null): $Parsed {
  const next = $source(t, tokens);
  const p = new $Glr(t, state);
  const { work, history, pending, buf } = p;
  const errors: SyntaxErrorInfo[] = [];
  if (!(max > 0)) max = $MAX_ERRORS;
  if (!(limit > 0)) limit = $GLR_LIMIT;
  if (!(maxDepth > 0)) maxDepth = $MAX_DEPTH;
  let count = $GLR_TOKENS;
  // There is no value at the end
  let lost = false;
  for (;;) {
    const live = history[history.length - 1]!;
    let made = false;
    let tok: Token;
    if (pending.length > 0) {
      const ins = pending.shift()!;
      if ("nt" in ins) {
        history.push($glrInsert(t, live, ins.nt, { kind: 0, value: ins.value, loc: ins.loc, text: "" }, work));
        continue;
      }
      tok = ins;
      made = lost;
    } else {
      tok = buf.length > 0 ? buf.shift()! : next();
    }
    const kind = tok.kind;
    if (kind === 1) {
      // An error token from the lexer has already been diagnosed
      const info = $tokenError(tok);
      errors.push(info);
      if (errors.length >= max) return { value: $VOID, errors };
      if (!t.recovers || !p.recover(tok, info)) {
        // Leave it out
        lost = true;
        p.errShifts = $ERR_SHIFTS;
      }
      continue;
    }
    work.max = limit * ++count;
    const nodes = $glrReduce(t, live, kind, work);
    if (nodes === null) {
      errors.push($syntaxError(tok.loc, $msg("too ambiguous: gave up after {0} reductions", String(work.max)), [], ""));
      return { value: $VOID, errors };
    }
    if (kind === 0) {
      for (const n of nodes) {
        if ($glrActions(t, n.state, 0).includes(-1)) {
          const value = $glrEval(t, n.edges[0]!, errors, max, maxDepth, x, seen);
          return { value: lost ? $VOID : value, errors };
        }
      }
    }
    const to = $glrShift(t, nodes, tok, work);
    if (to.length > 0) {
      if (made) {
        for (const n of to) for (const e of n.edges) e.void = true;
      }
      history.push(to);
      if (p.errShifts > 0) p.errShifts--;
      continue;
    }
    // No stack takes the token. As in $goOn, right after an error this is not reported
    const error = p.errShifts === 0 ? $glrSyntaxError(t, nodes, live, tok, work.num) : null;
    if (error !== null && errors.length + 1 >= max) {
      errors.push(error);
      return { value: $VOID, errors };
    }
    if (t.repair) {
      const how = $applyRepair(t, true, $glrTrial(t, work.num), live, tok, pending, buf, next, x);
      if (how !== null) {
        if (error !== null) errors.push($repaired(error, true, how));
        continue;
      }
    }
    if (error !== null) errors.push(error);
    if (p.errShifts === $ERR_SHIFTS && p.nest === 0) {
      const to = p.leavePlace(kind);
      if (to !== null) {
        if (to[1]) {
          // What was dropped ends where the last symbol ends
          const end = history[history.length - 1]![0]!.end;
          p.shiftError(to[0], new Loc(end, end), errors[errors.length - 1]!);
        } else p.back(to[0]);
        buf.unshift(tok);
        continue;
      }
    }
    if (t.recovers && p.recover(tok, errors[errors.length - 1]!)) continue;
    lost = true;
    if ($applyRepair(t, false, $glrTrial(t, work.num), live, tok, pending, buf, next, x) === null) return { value: $VOID, errors };
  }
}

// #if dialects
// ---------------- Other dialects ----------------
//
// After a syntax error the text is read with the tables of the other configurations of the features,
// the nearest first, until one takes all of it. What that one uses and the chosen one does not have is why the
// text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
// tokens. Every runtime does the same.

/** Conditions are numbers, 0 for what is in every dialect. */
interface $Dialects {
  /** The tables of a configuration */
  readonly table: (config: number) => $Tables;
  readonly lexer: (config: number) => $LexTables;
  /** What needs the condition ("": nothing to call it), and its text ("": something else is to blame) */
  readonly whens: readonly (readonly [string, string])[];
  /** holds[when * configs + config]: 1 if it holds */
  readonly holds: $Nums;
  readonly configs: number;
  /** The condition of each production, and where it is in the grammar with those of its symbols */
  readonly prods: $Nums;
  readonly live: $Nums;
  readonly terms: $Nums;
  /** The conditions of the states of the lexer that accept a skip with one */
  readonly skips: ReadonlyMap<number, number>;
  /** The configurations to try for each: as many for all */
  readonly tries: $Nums;
}

function $loadDialects(table: (config: number) => $Tables, lexer: (config: number) => $LexTables, whens: readonly (readonly [string, string])[], r: $Reader): $Dialects {
  const holds = r.nums();
  const [prods, live, terms, pairs, tries] = [r.nums(), r.nums(), r.nums(), r.nums(), r.nums()];
  const skips = new Map<number, number>();
  for (let i = 0; i < pairs.length; i += 2) skips.set(pairs[i]!, pairs[i + 1]!);
  return { table, lexer, whens, holds, configs: holds.length / whens.length, prods, live, terms, skips, tries };
}

function $has(d: $Dialects, when: number, config: number): boolean {
  return when === 0 || d.holds[when * d.configs + config] !== 0;
}

/** A place that needs a condition, by its number. */
type $Note = [Loc, number];

/** A piece of the text that a lexer skips: one match, or all until the lexical context that it enters is left. */
interface $Skip {
  /** Where it starts and ends */
  readonly start: number;
  end: number;
  /** The skips in it that the chosen dialect does not have */
  readonly notes: $Note[];
}

/** What the lexer skips in the text. */
function $skips(d: $Dialects, chosen: number, l: $LexTables, text: string): $Skip[] {
  const out: $Skip[] = [];
  const data = $utf8(text);
  const far: $Far = { states: new Map(), end: 0 };
  let pos = START_POS;
  // The piece that is being read
  let piece: { readonly start: number; readonly notes: $Note[] } | null = null;
  //@if contexts
  // The lexical contexts that were entered; how many there are around the piece, and around the last noted skip
  // while its context lasts (-1: there is none)
  const stack: number[] = [];
  let around = 0;
  let noted = -1;
  //@end
  for (let start = 0; start < data.length; ) {
    //@if contexts
    let state = stack.length > 0 ? l.starts[stack[stack.length - 1]!]! : l.start;
    const [length, acc] = $matchFar(far, l, state, data, start);
    //@else
    //@- let state = l.start;
    //@- const [length, acc] = $matchFar(far, l, data, start);
    //@end
    const last = start + Math.max(length, 1);
    const code = length > 0 ? acc : 0;
    if (code !== 0) for (let i = start; i < last; i++) state = l.rows[state * 256 + data[i]!]!;
    const end = $advance(data, pos, start, last);
    //@if contexts
    const depth = stack.length;
    const { specialFrom, special } = l.modes;
    const kind = code >= specialFrom ? special[code - specialFrom]![0] : code;
    const step = code >= specialFrom ? special[code - specialFrom]![2] : 0;
    if (step > 1) stack.push(step - 2);
    else if (step === 1) stack.pop();
    //@else
    //@- const kind = code;
    //@end
    //@if kept
    const skip = kind === 1 || kind >= l.modes.kinds;
    //@else
    //@- const skip = kind === 1;
    //@end
    if (skip) {
      //@if contexts
      if (piece === null) around = depth;
      const w = noted < 0 ? d.skips.get(state) ?? 0 : 0;
      //@else
      //@- const w = d.skips.get(state) ?? 0;
      //@end
      piece ??= { start: pos.offset, notes: [] };
      if (!$has(d, w, chosen)) {
        piece.notes.push([new Loc(pos, end), w]);
        //@if contexts
        noted = depth;
        //@end
      }
      //@if contexts
      if (stack.length <= noted) noted = -1;
      if (stack.length <= around) {
        //@else
        //@- {
        //@end
        // (One piece for several without notes)
        const before = out[out.length - 1];
        if (before !== undefined && before.end === piece.start && before.notes.length + piece.notes.length === 0) before.end = end.offset;
        else out.push({ ...piece, end: end.offset });
        piece = null;
      }
    } else {
      piece = null;
      //@if contexts
      noted = -1;
      //@end
    }
    start = last;
    pos = end;
  }
  return out;
}

/** The skips of the text as another dialect that the chosen one does not have, unless it skips the same text. */
function $noteSkips(d: $Dialects, chosen: number, other: number, text: string): $Note[] {
  if (d.skips.size === 0 || d.lexer(chosen) === d.lexer(other)) return [];
  const theirs = $skips(d, chosen, d.lexer(other), text).filter((p) => p.notes.length > 0);
  if (theirs.length === 0) return [];
  const mine = $skips(d, chosen, d.lexer(chosen), text);
  const notes: $Note[] = [];
  // What the chosen dialect skips without a token between
  let start = 0;
  let end = 0;
  let k = 0;
  for (const p of theirs) {
    for (; end < p.end && k < mine.length; k++) {
      const q = mine[k]!;
      if (q.start !== end) start = q.start;
      end = q.end;
    }
    if (start > p.start || end < p.end) for (const n of p.notes) notes.push(n);
  }
  return notes;
}

function $relex(l: $LexTables, text: string, x: unknown): Token[] {
  //@if kept
  return $lex(l, text, x, undefined);
  //@else
  //@- return $lex(l, text, x);
  //@end
}

/** Whether the condition a is enough for b. */
function $implies(d: $Dialects, a: number, b: number): boolean {
  for (let k = 0; k < d.configs; k++) if ($has(d, a, k) && !$has(d, b, k)) return false;
  return true;
}

/**
 * Add a place that needs a condition, unless the chosen dialect has it. If something else that begins there needs one
 * too, only the stronger one counts, by the better name.
 */
function $note(d: $Dialects, chosen: number, notes: $Note[], at: Loc, w: number): void {
  if ($has(d, w, chosen)) return;
  for (const n of notes) {
    if (n[0].start.offset !== at.start.offset) continue;
    const enough = $implies(d, n[1], w);
    const needed = $implies(d, w, n[1]);
    if (needed && (!enough || d.whens[w]![0] !== "")) n[1] = w;
    if (enough || needed) return;
  }
  notes.push([at, w]);
}

// #end
// #if lr-dialects
/**
 * A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the tokens from
 * `first` to `end` that it stands for; and how many phrases were found up to its end.
 */
interface $Span {
  readonly sym: number;
  readonly first: number;
  readonly end: number;
  readonly upto: number;
}

/** A phrase of a production that the chosen dialect does not have. `from`: the first phrase in it. */
interface $Phrase {
  readonly prod: number;
  readonly span: $Span;
  readonly parts: readonly $Span[];
  readonly from: number;
}

/** The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read. */
const $MAX_READS = 1000;

/** The text read as another dialect, against the tables of the chosen one. */
class $Reading {
  readonly d: $Dialects;
  readonly chosen: number;
  readonly t: $Tables;
  readonly tokens: { kind: number; readonly loc: Loc }[] = [];
  /** Inner ones and those further left first */
  readonly phrases: $Phrase[] = [];
  /** The symbols on the stack of the other dialect */
  readonly symbols: $Span[] = [];
  /** Stacks of states: each state with the index of the one below it, the bottom with its own */
  stacks: (readonly [number, number])[] = [];
  /**
   * For each nonterminal, once it is known, a state that can go on after it and the one that this leads to. What
   * a phrase can be does not depend on the state
   */
  readonly starts: Map<number, readonly [number, number] | null> = new Map();
  /** How many parts were read */
  reads = 0;

  constructor(d: $Dialects, chosen: number) {
    this.d = d;
    this.chosen = chosen;
    this.t = d.table(chosen);
  }

  /** The other dialect reads the last token, as this terminal. */
  shift(kind: number): void {
    const end = this.tokens.length;
    this.symbols.push({ sym: kind, first: end - 1, end, upto: this.phrases.length });
  }

  /** The other dialect reads the last n symbols as the nonterminal, before the token `at`. */
  reduce(prod: number, lhs: number, n: number, at: number): void {
    const { symbols, phrases } = this;
    const parts = symbols.splice(symbols.length - n);
    const isNew = !$has(this.d, this.d.live[prod]!, this.chosen);
    const span = { sym: -lhs - 1, first: n > 0 ? parts[0]!.first : at, end: at, upto: phrases.length + (isNew ? 1 : 0) };
    if (isNew) phrases.push({ prod, span, parts, from: symbols.length > 0 ? symbols[symbols.length - 1]!.upto : 0 });
    symbols.push(span);
  }

  /** What the chosen dialect does not have, at most $MAX_ERRORS. */
  notes(state: number): $Note[] {
    const { d, tokens } = this;
    const notes: $Note[] = [];
    // Phrases that the chosen dialect does not have, the first one last, each with the token where it fails (-1: its
    // condition says nothing)
    const todo = this.read(state, null, { sym: 0, first: 0, end: tokens.length - 1, upto: this.phrases.length }, 0).reverse();
    // Of each phrase: 1 once it was explained, 2 with a token
    const explained = new Uint8Array(this.phrases.length);
    while (notes.length < $MAX_ERRORS) {
      const next = todo.pop();
      if (next === undefined) break;
      const [k, at] = next;
      // (One that contains it may have it too)
      const how = at < 0 ? 1 : 2;
      if (explained[k]! >= how) continue;
      explained[k] = how;
      const { prod, span, parts } = this.phrases[k]!;
      if (at >= 0) $note(d, this.chosen, notes, span.first <= at && at < span.end ? tokens[at]!.loc : this.loc(span), d.prods[prod]!);
      const inner: [number, number][] = [];
      let from = this.phrases[k]!.from;
      for (const part of parts) {
        if (part.sym >= 0) {
          $note(d, this.chosen, notes, this.loc(part), d.terms[part.sym]!);
        } else {
          const start = this.start(-part.sym - 1);
          if (start !== null) {
            for (const x of this.read(start[0], start[1], part, from)) inner.push(x);
          } else {
            // The chosen dialect does not have the nonterminal at all. So its productions are not what is missing, but
            // for the one with the token
            inner.push([part.upto - 1, part.first <= at && at < part.end ? at : -1]);
          }
        }
        from = part.upto;
      }
      while (inner.length > 0) todo.push(inner.pop()!);
    }
    return notes;
  }

  start(nt: number): readonly [number, number] | null {
    let found = this.starts.get(nt);
    if (found === undefined) {
      found = null;
      for (let s = 0; s < this.t.gotoBase.length && found === null; s++) {
        const to = $goto(this.t, s, nt);
        if (to >= 0) found = [s, to];
      }
      this.starts.set(nt, found);
    }
    return found;
  }

  loc(s: $Span): Loc {
    const start = this.tokens[s.first]!.loc.start;
    return new Loc(start, s.end > s.first ? this.tokens[s.end - 1]!.loc.end : start);
  }

  /**
   * Read the tokens of the span as the chosen dialect does, from the state, up to `goal` (null: the whole text). Where
   * that fails, a phrase of the other dialect is why, which counts as read then. Gives these, each with the token.
   * `from`: the first phrase in the span.
   */
  read(state: number, goal: number | null, span: $Span, from: number): [number, number][] {
    const found: [number, number][] = [];
    if (++this.reads > $MAX_READS) return found;
    this.stacks = [[state, 0]];
    // The stack before each token
    const before: number[] = [0];
    let i = span.first;
    while (found.length < $MAX_ERRORS) {
      const top = before[i - span.first]!;
      const kind = this.tokens[i]!.kind;
      if (i < span.end) {
        const after = this.take(top, kind, kind);
        if (after >= 0) {
          i++;
          before[i - span.first] = after;
          continue;
        }
      } else if (goal === null ? this.take(top, 0, 0) >= 0 : this.ends(top, goal, kind)) {
        break;
      }
      // The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token that it
      // does not have must be in the phrase
      const isNew = i < span.end && !$has(this.d, this.d.terms[kind]!, this.chosen);
      let after = -1;
      let k = from;
      for (; k < span.upto; k++) {
        const p = this.phrases[k]!.span;
        if (p.first > i || p.end < i || (p.end === i && isNew)) continue;
        after = this.take(before[p.first - span.first]!, p.sym, this.tokens[p.first]!.kind);
        if (after >= 0) break;
      }
      // (None: only precedences differ)
      if (after < 0) break;
      found.push([k, i]);
      from = k + 1;
      i = this.phrases[k]!.span.end;
      before[i - span.first] = after;
    }
    return found;
  }

  push(state: number, below: number): number {
    return this.stacks.push([state, below]) - 1;
  }

  /** The stack after the symbol, or -1 if it does not fit. `next`: the terminal that causes the reductions before a nonterminal. */
  take(top: number, sym: number, next: number): number {
    for (let steps = 0; steps < $TRIAL_STEPS && top >= 0; steps++) {
      const state = this.stacks[top]![0];
      const code = $act(this.t, state, next);
      if (sym < 0) {
        const to = $goto(this.t, state, -sym - 1);
        if (to >= 0) return this.push(to, top);
      } else {
        if (code === $NONE) return -1;
        if (code === -1) return top;
        if (code >= 0) return this.push(code, top);
      }
      top = this.reduced(top, code);
    }
    return -1;
  }

  /** Whether what is on the stack is a phrase that leads to the state `goal`. */
  ends(top: number, goal: number, next: number): boolean {
    for (let steps = 0; steps < $TRIAL_STEPS && top >= 0; steps++) {
      const [state, below] = this.stacks[top]!;
      if (state === goal && below === 0 && top !== 0) return true;
      top = this.reduced(top, $act(this.t, state, next));
    }
    return false;
  }

  /**
   * The stack after a reduction: by the code, if it is one, else by the production that the state reduces by most often
   * (what follows a phrase may not be possible where it is read here). -1 if there is none, or not on this stack.
   */
  reduced(top: number, code: number): number {
    const t = this.t;
    const state = this.stacks[top]![0];
    let prod = -1;
    if (code <= -2 && code !== $NONE) {
      prod = -code - 2;
    } else {
      for (let k = 0; k < t.nTerms && prod < 0; k++) {
        const c = $act(t, state, k);
        if (c <= -2 && c !== $NONE) prod = t.actDefault[state]!;
      }
      if (prod < 0) return -1;
    }
    const [lhs, n] = t.prods[prod]!;
    for (let i = 0; i < n; i++) {
      if (top === 0) return -1;
      top = this.stacks[top]![1];
    }
    const to = $goto(t, this.stacks[top]![0], lhs);
    return to < 0 ? -1 : this.push(to, top);
  }
}

//@fx
/**
 * Read the text as the dialect `other` from the start state, and note what the chosen one does not have. Null
 * if it is an error there too. The actions run, since what a token is may depend on their effects, and an error of one is
 * an error.
 */
function $try(d: $Dialects, chosen: number, other: number, state: number, text: string, limits: $Limits, host: () => $Cx): $Note[] | null {
  const t = d.table(other);
  const l = d.lexer(other);
  const r = new $Reading(d, chosen);
  const x = host();
  const tokens = $relex(l, text, x.x);
  let cp: $Cp = $start(t, state, x).withMaxDepth(limits[1]);
  for (;;) {
    if (cp.kind === "InputNeeded") {
      const tok = tokens[r.tokens.length]!;
      if (tok.kind === 1) return null;
      r.tokens.push({ kind: tok.kind, loc: tok.loc });
      cp = cp.offer(tok);
    } else if (cp.kind === "Shifting") {
      const kind = cp.before.$read;
      r.tokens[r.tokens.length - 1]!.kind = kind;
      r.shift(kind);
      cp = cp.resume();
    } else if (cp.kind === "AboutToReduce") {
      const [lhs, n] = t.prods[cp.production]!;
      r.reduce(cp.production, lhs, n, r.tokens.length - (cp.env.$la === null ? 0 : 1));
      cp = cp.resume();
    } else {
      return cp.kind === "Accepted" ? [...r.notes(state), ...$noteSkips(d, chosen, other, text)] : null;
    }
  }
}
//@plain
//- /**
//-  * Read the text as the dialect `other` from the start state, and note what the chosen one does not have. Null
//-  * if it is an error there too.
//-  */
//- function $try(d: $Dialects, chosen: number, other: number, state: number, text: string, limits: $Limits, x: unknown): $Note[] | null {
//-   const t = d.table(other);
//-   const l = d.lexer(other);
//-   const r = new $Reading(d, chosen);
//-   const stack = [state];
//-   for (const { kind, loc } of $relex(l, text, x)) {
//-     if (kind === 1) return null;
//-     const at = r.tokens.length;
//-     r.tokens.push({ kind, loc });
//-     for (;;) {
//-       const code = $act(t, stack[stack.length - 1]!, kind);
//-       if (code === $NONE) return null;
//-       if (code === -1) return [...r.notes(state), ...$noteSkips(d, chosen, other, text)];
//-       if (code >= 0) {
//-         stack.push(code);
//-         r.shift(kind);
//-         break;
//-       }
//-       const [lhs, n] = t.prods[-code - 2]!;
//-       r.reduce(-code - 2, lhs, n, at);
//-       stack.length -= n;
//-       stack.push($goto(t, stack[stack.length - 1]!, lhs));
//-     }
//-   }
//-   return null;
//- }
//@end

// #end
// #if glr-dialects
/**
 * Read the text as the dialect `other` from the start state, and note what the chosen one does not have. Null
 * if it is an error there too. The actions do run: which reading is the best is known only then.
 */
function $try(d: $Dialects, chosen: number, other: number, state: number, text: string, limits: $Limits, x: unknown): $Note[] | null {
  const notes: $Note[] = [];
  const seen = (token: boolean, i: number, loc: Loc): void => {
    if (notes.length < $MAX_ERRORS) $note(d, chosen, notes, loc, token ? d.terms[i]! : d.prods[i]!);
  };
  if ($glrRun(d.table(other), state, $relex(d.lexer(other), text, x), 1, limits[0], limits[1], x, seen).errors.length > 0) return null;
  return [...notes, ...$noteSkips(d, chosen, other, text)];
}

// #end
// #if dialects
/** Of a GLR parser, and of the depth of the values (0: the default) */
type $Limits = readonly [number, number];

//@fx
/** Makes what actions get */
type $Dx = () => $Cx;
//@plain
//- type $Dx = unknown;
//@end

/**
 * The nearest dialect that takes the text, and why the chosen one does not, in the order of the text (at most $MAX_ERRORS):
 * the first with reasons, else the first (only precedences may differ). Null if there is none.
 */
function $dialect(d: $Dialects, chosen: number, state: number, text: string, limits: $Limits, x: $Dx): { readonly other: number; readonly why: SyntaxErrorInfo[] } | null {
  const n = d.tries.length / d.configs;
  let first: { readonly other: number; readonly why: SyntaxErrorInfo[] } | null = null;
  for (const other of d.tries.subarray(chosen * n, chosen * n + n)) {
    const notes = $try(d, chosen, other, state, text, limits, x);
    if (notes === null) continue;
    if (notes.length === 0) {
      first ??= { other, why: [] };
      continue;
    }
    notes.sort((a, b) => a[0].start.offset - b[0].start.offset);
    const why = notes.slice(0, $MAX_ERRORS).map(([loc, w]) => {
      const [what, when] = d.whens[w]!;
      return $syntaxError(loc, what === "" ? $msg("requires {0}", $text(when)) : $msg("{0} requires {1}", $text(what), $text(when)), [], "");
    });
    return { other, why };
  }
  return first;
}

/**
 * Parse the text as the chosen dialect, by `parse`. If it is of another one, the errors say so, or with a level
 * it is parsed as that, and `first` gets the reports of that level.
 */
function $runDialects(parse: (config: number) => $Parsed, d: $Dialects, chosen: number, state: number, text: string, max: number, limits: $Limits, x: $Dx, lenient: Level | undefined, first: Report[]): $Parsed {
  const r = parse(chosen);
  // (An error that an action made has no `found`)
  if (r.errors.every((e) => e.found === "")) return r;
  const found = $dialect(d, chosen, state, text, limits, x);
  if (found === null) return r;
  if (lenient === undefined) {
    if (found.why.length === 0) return r;
    const errors = [...found.why, ...r.errors.filter((e) => e.found === "")];
    errors.sort((a, b) => a.loc.start.offset - b.loc.start.offset);
    return { value: r.value, errors: errors.slice(0, max > 0 ? max : $MAX_ERRORS) };
  }
  if (lenient !== "none") {
    const out = new $Reporter(null);
    // (If it is not known why, the errors tell where)
    const why = found.why.length > 0 ? found.why : r.errors.filter((e) => e.found !== "");
    for (const e of why) out.add(lenient, null, $said(e), e.loc);
    first.push(...out.out);
  }
  return parse(found.other);
}

// #end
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
  // (Not with join, which would copy the text of what is inside once for each level around it)
  let s = "[";
  for (let i = 0; i < xs.length; i++) s += (i > 0 ? " " : "") + f(xs[i]!);
  return s + "]";
}

function $sexpNode(parts: readonly string[], open: string, close: string): string {
  if (parts.length === 1 && open === "(") return parts[0]!;
  let s = open + parts[0]!;
  for (let i = 1; i < parts.length; i++) s += " " + parts[i]!;
  return s + close;
}

function $sexpSyntaxError(e: SyntaxErrorInfo): string {
  return `{SyntaxError :loc ${$sexpLoc(e.loc)} :message ${$sexpStr(e.message)} :expected ${$sexpList(e.expected, $sexpStr)} :found ${$sexpStr(e.found)}}`;
}

// ---------------------------------------------------------------------------
// end of polypact runtime
// ---------------------------------------------------------------------------
