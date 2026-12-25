    // ---------------------------------------------------------------------------
    // polypact runtime (Java). Generated code; do not edit.
    // ---------------------------------------------------------------------------

    /** A source position. {@code offset} is an index into the text, a String; {@code line} and {@code col} are 1-based ({@code col} counts characters: code points). */
    public record Pos(int offset, int line, int col) {
        @Override
        public String toString() {
            return line + ":" + col;
        }
    }

    /** A half-open range [start, end). */
    public record Loc(Pos start, Pos end) {
        @Override
        public String toString() {
            return start + "-" + end;
        }
    }

    /** The position of the first character. */
    public static final Pos START_POS = new Pos(0, 1, 1);

    /** The empty location at the start of the input. */
    public static final Loc NO_LOC = new Loc(START_POS, START_POS);

    /** The value of Pact's unit type {@code ()}. */
    public enum Unit {
        UNIT;

        @Override
        public String toString() {
            return "()";
        }
    }

    /**
     * One lexical, syntax or semantic-action error. It is also the value of the {@code error}
     * symbol in actions (the spec type {@code SyntaxError}). {@code found} is the display name of
     * the offending token ("" for action errors).
     */
    // #if !locale
    public record SyntaxError(Loc loc, String message, List<String> expected, String found) {
    // #end
    // #if locale
    // (source is the message for messageIn: its template and arguments)
    public record SyntaxError(Loc loc, String message, List<String> expected, String found, String source) {
        public SyntaxError(Loc loc, String message, List<String> expected, String found) {
            this(loc, message, expected, found, "");
        }

        /** The message in a language of {@code LOCALES}. What that does not translate stays English. */
        public String messageIn(String locale) {
            return tyRender(tySaid(this), tyLocale(locale));
        }

    // #end
        @Override
        public String toString() {
            return loc.start() + ": " + message;
        }
    }

    /** An error with a message that tyText or tyMsg made. */
    static SyntaxError tyError(Loc loc, String message, List<String> expected, String found) {
        // #if locale
        return new SyntaxError(loc, tyRender(message, java.util.Map.of()), expected, found, message);
        // #end
        // #if !locale
        return new SyntaxError(loc, message, expected, found);
        // #end
    }

    /** The message of an error as an argument of another. */
    static String tySaid(SyntaxError e) {
        // #if locale
        if (!e.source.isEmpty()) {
            return e.source;
        }
        // #end
        return tyText(e.message);
    }

    /** A template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0}. */
    static String tyFill(String template, List<String> args) {
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < template.length(); i++) {
            if (template.charAt(i) == '{') {
                boolean quoted = i + 1 < template.length() && template.charAt(i + 1) == '{';
                int from = quoted ? i + 2 : i + 1, j = from, k = 0;
                for (; j < template.length() && template.charAt(j) >= '0' && template.charAt(j) <= '9'; j++) {
                    k = Math.min(k * 10 + template.charAt(j) - '0', args.size());
                }
                if (j > from && j < template.length() && template.charAt(j) == '}') {
                    b.append(quoted ? template.substring(i + 1, j + 1) : k < args.size() ? args.get(k) : template.substring(i, j + 1));
                    i = j;
                    continue;
                }
            }
            b.append(template.charAt(i));
        }
        return b.toString();
    }

    // #if locale
    /**
     * Makes a message from its source, which keeps what messageIn translates apart from the rest:
     * \1 t \3 is the message t, \1 t \2 a \2 b \3 the template t with the arguments a and b, which are
     * sources too. What is outside of them is the same in all languages. \1 to \4 themselves are written as
     * \4 and A to D.
     */
    static String tyRender(String source, java.util.Map<String, String> table) {
        java.util.ArrayDeque<ArrayList<String>> outer = new java.util.ArrayDeque<>();
        ArrayList<String> parts = new ArrayList<>();
        StringBuilder b = new StringBuilder();
        for (int i = 0; i < source.length(); i++) {
            char c = source.charAt(i);
            switch (c) {
                case 1 -> {
                    parts.add(b.toString());
                    outer.push(parts);
                    parts = new ArrayList<>();
                    b.setLength(0);
                }
                case 2 -> {
                    parts.add(b.toString());
                    b.setLength(0);
                }
                case 3 -> {
                    parts.add(b.toString());
                    String t = table.getOrDefault(parts.get(0), parts.get(0));
                    if (parts.size() > 1) {
                        t = tyFill(t, parts.subList(1, parts.size()));
                    }
                    parts = outer.pop();
                    b.setLength(0);
                    b.append(parts.remove(parts.size() - 1)).append(t);
                }
                case 4 -> {
                    i++;
                    b.append((char) (source.charAt(i) & 7));
                }
                default -> b.append(c);
            }
        }
        return b.toString();
    }

    // #end
    /** Text that is not translated, as an argument of tyMsg. */
    static String tyQuote(String s) {
        // #if locale
        for (int i = 0; i < s.length(); i++) {
            if (s.charAt(i) >= 1 && s.charAt(i) <= 4) {
                StringBuilder b = new StringBuilder();
                for (char c : s.toCharArray()) {
                    if (c >= 1 && c <= 4) {
                        b.append((char) 4).append((char) (c + 0x40));
                    } else {
                        b.append(c);
                    }
                }
                return b.toString();
            }
        }
        // #end
        return s;
    }

    /** A message or a name without arguments. */
    static String tyText(String s) {
        // #if locale
        s = "\001" + tyQuote(s) + "\003";
        // #end
        return s;
    }

    /** A message: a template and its arguments, from tyMsg, tyText and tyQuote. */
    static String tyMsg(String template, String... args) {
        // #if locale
        return "\001" + template + "\002" + String.join("\002", args) + "\003";
        // #end
        // #if !locale
        return tyFill(template, List.of(args));
        // #end
    }

    /**
     * Thrown by the parse functions: what is wrong with the input. The message is the first syntax
     * error, or if there is none the first error-level report, and how many more there are.
     */
    public static final class ParseError extends RuntimeException {
        private static final long serialVersionUID = 1L;
        private final transient List<SyntaxError> errors;
        private final transient List<Report> diagnostics;
        private final boolean hasValue;
        private final transient Object value;

        ParseError(List<SyntaxError> errors, List<Report> diagnostics, boolean hasValue, Object value) {
            super(message(errors, diagnostics), null, false, false);
            this.errors = errors;
            this.diagnostics = diagnostics;
            this.hasValue = hasValue;
            this.value = value;
        }

        /** The syntax errors in input order: a parser goes on after an error to find the others. */
        public List<SyntaxError> errors() {
            return errors;
        }

        /** What the start rule's {@code #[check]} function reported, in the order it reported them. */
        public List<Report> diagnostics() {
            return diagnostics;
        }

        /**
         * Whether there is a value all the same. With syntax errors there is one only if the grammar
         * says how to go on with one ({@code error} rules, {@code #[repair]}).
         */
        public boolean hasValue() {
            return hasValue;
        }

        /** The value that the parse function would have returned, or null if there is none. */
        public Object value() {
            return value;
        }

        private static String message(List<SyntaxError> errors, List<Report> diagnostics) {
            String first = errors.isEmpty() ? null : errors.get(0).toString();
            int more = Math.max(errors.size() - 1, 0);
            for (Report r : diagnostics) {
                if (r.level() != Level.ERROR) {
                    continue;
                }
                if (first == null) {
                    first = r.loc().start() + ": " + r.message();
                } else {
                    more++;
                }
            }
            return first + (more == 0 ? "" : more == 1 ? " (and 1 more error)" : " (and " + more + " more errors)");
        }
        // #if locale

        /** {@code getMessage()} in a language of {@code LOCALES}. */
        public String messageIn(String locale) {
            String first = errors.isEmpty() ? null : tySaid(errors.get(0));
            Loc loc = errors.isEmpty() ? NO_LOC : errors.get(0).loc();
            int more = Math.max(errors.size() - 1, 0);
            for (Report r : diagnostics) {
                if (r.level() != Level.ERROR) {
                    continue;
                }
                if (first == null) {
                    first = r.source();
                    loc = r.loc();
                } else {
                    more++;
                }
            }
            if (more == 1) {
                first = tyMsg("{0} (and 1 more error)", first);
            } else if (more > 1) {
                first = tyMsg("{0} (and {1} more errors)", first, Integer.toString(more));
            }
            return loc.start() + ": " + tyRender(first, tyLocale(locale));
        }
        // #end
    }

    /**
     * Thrown by extern implementations to report an error at the rule being reduced (or at the
     * token, for a token conversion).
     */
    public static class ActionError extends RuntimeException {
        private static final long serialVersionUID = 1L;

        public ActionError(String message) {
            super(message);
        }
    }

    /**
     * An error raised by generated code ({@code fail}, {@code parse_int}, ...), with its location. Its
     * message is one that tyText or tyMsg made.
     */
    static final class TyActionFailure extends RuntimeException {
        private static final long serialVersionUID = 1L;
        final transient Loc loc;

        TyActionFailure(String message, Loc loc) {
            super(message, null, false, false);
            this.loc = loc;
        }
    }

    /**
     * The level of a report of a {@code #[check]} function. {@code DEFAULT}, in {@code Levels},
     * keeps the level the check function reports a diagnostic at; {@code NONE} drops it.
     */
    public enum Level {
        DEFAULT, NONE, WARNING, ERROR;

        @Override
        public String toString() {
            return name().toLowerCase(java.util.Locale.ROOT);
        }
    }

    /** A {@code diagnostic} declaration: its code ("" if it has none) and its name in kebab-case. */
    public record DiagnosticInfo(String code, String name) {}

    /**
     * What a {@code #[check]} function reported: the level (never NONE or DEFAULT), the diagnostic
     * if one was given, the message and where.
     */
    // #if !locale
    public record Report(Level level, Optional<Diagnostic> diagnostic, String message, Loc loc) {}
    // #end
    // #if locale
    public record Report(Level level, Optional<Diagnostic> diagnostic, String message, Loc loc, String source) {
        /** {@code SyntaxError.messageIn} */
        public String messageIn(String locale) {
            return tyRender(source, tyLocale(locale));
        }
    }
    // #end

    /** Collects the reports of a check function; {@code levelOf} gives the host's override (DEFAULT: none). */
    static final class TyReporter {
        final java.util.function.Function<Diagnostic, Level> levelOf;
        final ArrayList<Report> out = new ArrayList<>();

        TyReporter(java.util.function.Function<Diagnostic, Level> levelOf) {
            this.levelOf = levelOf;
        }

        /** The level of a report of d (or null) at level, overridden by the levels (NONE: dropped). */
        Level level(Level level, Diagnostic d) {
            if (d != null && levelOf != null) {
                Level l = levelOf.apply(d);
                if (l != Level.DEFAULT) {
                    return l;
                }
            }
            return level;
        }

        /** Records a report at the level that level() gave (the message is built only then). */
        void add(Level level, Diagnostic d, String message, Loc loc) {
            // #if locale
            out.add(new Report(level, Optional.ofNullable(d), tyRender(message, java.util.Map.of()), loc, message));
            // #end
            // #if !locale
            out.add(new Report(level, Optional.ofNullable(d), message, loc));
            // #end
        }
    }

    /** Runs a check function; an error raised in it ({@code fail}) is the last report. */
    static List<Report> tyRunCheck(java.util.function.Function<Diagnostic, Level> levelOf, java.util.function.Consumer<TyReporter> f) {
        TyReporter r = new TyReporter(levelOf);
        try {
            f.accept(r);
        } catch (TyActionFailure e) {
            r.add(Level.ERROR, null, e.getMessage(), e.loc);
        } catch (ActionError e) {
            r.add(Level.ERROR, null, tyText(e.getMessage()), NO_LOC);
        }
        return List.copyOf(r.out);
    }

    /** What a parser returns: the value, whether there is one, and the syntax errors. */
    record TyParsed(Object value, boolean ok, List<SyntaxError> errors) {}

    /**
     * The value of a parse, or a ParseError with what is wrong. {@code check} (null: none) runs the check
     * function, and {@code out} (null: none) gets the reports.
     */
    static Object tyResult(
        TyParsed r,
        java.util.function.Function<Object, List<Report>> check,
        // #if dialects
        // Reports to give before them
        List<Report> first,
        // #end
        List<Report> out
    ) {
        List<Report> reports = r.ok() && check != null ? check.apply(r.value()) : List.of();
        // #if dialects
        if (!first.isEmpty()) {
            first.addAll(reports);
            reports = List.copyOf(first);
        }
        // #end
        if (out != null) {
            out.addAll(reports);
        }
        boolean failed = !r.errors().isEmpty();
        for (Report d : reports) {
            failed |= d.level() == Level.ERROR;
        }
        if (failed) {
            throw new ParseError(r.errors(), reports, r.ok(), r.value());
        }
        return r.value();
    }

    /**
     * One token. {@code kind} is a terminal number ({@code TOK_*}); kind 1 (ERROR) carries a
     * {@link SyntaxError}. {@code value} is null for tokens without a value.
     */
    public record Token(int kind, Object value, Loc loc, String text) {}

    /** Calls an extern whose errors are at loc. */
    static <T> T tyExternAt(Loc loc, java.util.function.Supplier<T> call) {
        try {
            return call.get();
        } catch (ActionError e) {
            throw new TyActionFailure(tyText(e.getMessage()), loc);
        }
    }

    /** x at another location, which is evaluated first. */
    static <T> T tyWithLoc(Loc loc, T x, java.util.function.BiFunction<T, Loc, T> withLoc) {
        return withLoc.apply(x, loc);
    }

    /** The list without its first n elements. */
    static <T> List<T> tyDrop(List<T> a, int n) {
        return a.subList(n, a.size());
    }

    /**
     * A list made by {@code [x, ..xs]} from 8 elements on: the {@code size} elements from {@code start}
     * on of an array. A list may be used as a stack, which grows at its front: the array may have room
     * there, and an element prepended to the newest list in it goes there. Every element is written
     * once, so older lists never change; {@code low} makes sure of it when threads share a list.
     */
    private static final class TyStack<T> extends java.util.AbstractList<T> implements java.util.RandomAccess {
        private final Object[] items;
        /** Where the used part of the array starts. */
        private final java.util.concurrent.atomic.AtomicInteger low;
        private final int start;
        private final int size;
        /** How many elements were prepended in a row to make the list. */
        private final int run;

        private TyStack(Object[] items, java.util.concurrent.atomic.AtomicInteger low, int start, int size, int run) {
            this.items = items;
            this.low = low;
            this.start = start;
            this.size = size;
            this.run = run;
        }

        /**
         * A copy of {@code t} with {@code h} in front of it. It has room for twice as many elements
         * as were prepended in a row before, and at most for as many as it has: a stack takes
         * amortized constant time, and other lists have no room.
         */
        static <T> TyStack<T> copy(T h, List<T> t, int run) {
            int n = t.size();
            int room = Math.min(2 * run, n);
            Object[] items = new Object[room + 1 + n];
            items[room] = h;
            if (t instanceof TyStack<T> s) {
                System.arraycopy(s.items, s.start, items, room + 1, n);
            } else {
                int i = room + 1;
                for (T x : t) {
                    items[i++] = x;
                }
            }
            return new TyStack<>(items, new java.util.concurrent.atomic.AtomicInteger(room), room, n + 1, run + 1);
        }

        TyStack<T> prepend(T h) {
            if (start > 0 && low.compareAndSet(start, start - 1)) {
                items[start - 1] = h;
                return new TyStack<>(items, low, start - 1, size + 1, run + 1);
            }
            // The array is full if this is the newest list in it. It is then marked as if it had a
            // newer one, so that only the first list made from this one gets room.
            return copy(h, this, start == 0 && low.compareAndSet(0, -1) ? run : 0);
        }

        @Override
        @SuppressWarnings("unchecked")
        public T get(int i) {
            return (T) items[start + java.util.Objects.checkIndex(i, size)];
        }

        @Override
        public int size() {
            return size;
        }

        @Override
        public List<T> subList(int from, int to) {
            java.util.Objects.checkFromToIndex(from, to, size);
            return new TyStack<>(items, low, start + from, to - from, run);
        }

        @Override
        public Object[] toArray() {
            return java.util.Arrays.copyOfRange(items, start, start + size, Object[].class);
        }
    }

    static <T> List<T> tyCons(T h, List<T> t) {
        if (t.size() >= 8) {
            return t instanceof TyStack<T> s ? s.prepend(h) : TyStack.copy(h, t, 0);
        }
        ArrayList<T> r = new ArrayList<>(t.size() + 1);
        r.add(h);
        r.addAll(t);
        return Collections.unmodifiableList(r);
    }

    static <T> List<T> tyAppend(List<T> a, List<T> b) {
        if (a.isEmpty()) {
            return b;
        }
        if (b.isEmpty()) {
            return a;
        }
        ArrayList<T> r = new ArrayList<>(a.size() + b.size());
        r.addAll(a);
        r.addAll(b);
        return Collections.unmodifiableList(r);
    }

    static <T> List<T> tyRev(List<T> a) {
        ArrayList<T> r = new ArrayList<>(a);
        Collections.reverse(r);
        return Collections.unmodifiableList(r);
    }

    // `==` on values that may be boxed: the parameters unbox them
    static boolean tyEqInt(long a, long b) {
        return a == b;
    }

    static boolean tyEqFloat(double a, double b) {
        return a == b;
    }

    static boolean tyEqBool(boolean a, boolean b) {
        return a == b;
    }

    static String tyConcat(List<String> a) {
        return String.join("", a);
    }

    static String tyStringOfInt(long n) {
        return Long.toString(n);
    }

    // The integer built-ins: division truncates toward zero and gives 0 for a zero divisor; shifts
    // by a count outside 0..63 give 0
    // The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign
    // of a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
    // outside 0..63 are errors. (+, - and * wrap in Java as in Pact.)
    static long tyIntDiv(long a, long b, Loc loc) {
        if (b == 0) {
            throw new TyActionFailure(tyText("division by zero"), loc);
        }
        if (b == -1 && a == Long.MIN_VALUE) {
            throw new TyActionFailure(tyText("integer overflow in division"), loc);
        }
        return a / b;
    }

    static long tyIntRem(long a, long b, Loc loc) {
        if (b == 0) {
            throw new TyActionFailure(tyText("division by zero"), loc);
        }
        return b == -1 ? 0 : a % b;
    }

    static long tyIntShl(long a, long b, Loc loc) {
        if (b < 0 || b > 63) {
            throw new TyActionFailure(tyMsg("shift count out of range: {0}", Long.toString(b)), loc);
        }
        return a << b;
    }

    static long tyIntShr(long a, long b, Loc loc) {
        if (b < 0 || b > 63) {
            throw new TyActionFailure(tyMsg("shift count out of range: {0}", Long.toString(b)), loc);
        }
        return a >> b;
    }

    /** The characters of s, each as a string. */
    static List<String> tyChars(String s) {
        ArrayList<String> out = new ArrayList<>();
        s.codePoints().forEach(c -> out.add(new String(Character.toChars(c))));
        return Collections.unmodifiableList(out);
    }

    static long tyCharCode(String s) {
        return s.isEmpty() ? -1 : s.codePointAt(0);
    }

    static String tyCharOf(long n) {
        if (n < 0 || n > 0x10FFFF || (n >= 0xD800 && n <= 0xDFFF)) {
            return "\uFFFD";
        }
        return new String(Character.toChars((int) n));
    }

    static boolean tyIsDigits(String s, int from) {
        if (s.length() <= from) {
            return false;
        }
        for (int i = from; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c < '0' || c > '9') {
                return false;
            }
        }
        return true;
    }

    static long tyIntOfString(String s, Loc loc) {
        if (!tyIsDigits(s, s.startsWith("-") ? 1 : 0)) {
            throw new TyActionFailure(tyMsg("parse_int: invalid integer {0}", tyPyRepr(s)), loc);
        }
        try {
            return Long.parseLong(s);
        } catch (NumberFormatException e) {
            throw new TyActionFailure(tyMsg("parse_int: integer out of range {0}", tyPyRepr(s)), loc);
        }
    }

    static double tyFloatOfString(String s, Loc loc) {
        int k = 0;
        while (k < s.length() && (s.charAt(k) == '+' || s.charAt(k) == '-')) {
            k++;
        }
        if (k > 1 || !tyIsFloatSyntax(s.substring(k))) {
            throw new TyActionFailure(tyMsg("parse_float: invalid float {0}", tyPyRepr(s)), loc);
        }
        return Double.parseDouble(s);
    }

    /** [0-9]+(\.[0-9]*)? | \.[0-9]+, then an optional exponent */
    static boolean tyIsFloatSyntax(String s) {
        int i = 0, n = s.length(), m = 0;
        while (i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
            i++;
            m++;
        }
        if (i < n && s.charAt(i) == '.') {
            i++;
            while (i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
                i++;
                m++;
            }
        }
        if (m == 0) {
            return false;
        }
        if (i < n && (s.charAt(i) == 'e' || s.charAt(i) == 'E')) {
            i++;
            if (i < n && (s.charAt(i) == '+' || s.charAt(i) == '-')) {
                i++;
            }
            int j = i;
            while (i < n && s.charAt(i) >= '0' && s.charAt(i) <= '9') {
                i++;
            }
            if (i == j) {
                return false;
            }
        }
        return i == n;
    }

    /** Quotes a string the way Python's repr does (only ASCII control characters and lone surrogates are escaped). */
    static String tyPyRepr(String s) {
        char q = s.indexOf('\'') >= 0 && s.indexOf('"') < 0 ? '"' : '\'';
        StringBuilder b = new StringBuilder();
        b.append(q);
        s.codePoints().forEach(r -> {
            if (r == '\\') {
                b.append("\\\\");
            } else if (r == q) {
                b.append('\\').append((char) r);
            } else if (r == '\n') {
                b.append("\\n");
            } else if (r == '\t') {
                b.append("\\t");
            } else if (r == '\r') {
                b.append("\\r");
            } else if (r < 0x20 || r == 0x7f) {
                b.append("\\x").append(Character.forDigit(r >> 4, 16)).append(Character.forDigit(r & 15, 16));
            } else if (r >= 0xD800 && r <= 0xDFFF) {
                b.append("\\u").append(Integer.toHexString(r));
            } else {
                b.appendCodePoint(r);
            }
        });
        b.append(q);
        return b.toString();
    }

    /** Whether a location is empty. (Tokens from outside may have only lines and columns, or only offsets.) */
    static boolean tyIsEmpty(Loc l) {
        Pos a = l.start(), b = l.end();
        return a == b || a.offset() == b.offset() && a.line() == b.line() && a.col() == b.col();
    }

    /** The location of the symbols from (inclusive) to (exclusive): from the first that is not empty to the last. */
    static Loc tyCovered(Loc[] locs, int from, int to) {
        Pos end = locs[to - 1].end();
        for (int i = from; i < to; i++) {
            Loc l = locs[i];
            if (!tyIsEmpty(l)) {
                return new Loc(l.start(), end);
            }
        }
        return new Loc(end, end);
    }

    static Loc tyRangeLoc(Loc[] locs, int base, int lo, int hi, Loc loc) {
        if (lo < hi) {
            return tyCovered(locs, base + lo, base + hi);
        }
        Pos p = lo > 0 ? locs[base + lo - 1].end() : loc.start();
        return new Loc(p, p);
    }

    // ---------------- Tables ----------------

    // The element types of the tables here (TyActCol, TyLexTrans, ...) stand for the narrowest that hold
    // them: char, short or int.

    /**
     * Reads tables: zlib-compressed bytes, one per character, which are strings (their number, then the length and the
     * UTF-8 bytes of each, numbers as varints) and arrays (see next).
     */
    static final class TyReader {
        final byte[] b;
        int i;
        final String[] strs;

        TyReader(String[] chunks) {
            byte[] z = String.join("", chunks).getBytes(java.nio.charset.StandardCharsets.ISO_8859_1);
            java.util.zip.Inflater inf = new java.util.zip.Inflater();
            inf.setInput(z);
            java.io.ByteArrayOutputStream out = new java.io.ByteArrayOutputStream(z.length * 4);
            byte[] buf = new byte[1 << 16];
            try {
                while (!inf.finished()) {
                    int n = inf.inflate(buf);
                    if (n == 0 && (inf.needsInput() || inf.needsDictionary())) {
                        break;
                    }
                    out.write(buf, 0, n);
                }
            } catch (java.util.zip.DataFormatException e) {
                throw new IllegalStateException("polypact: corrupt tables", e);
            } finally {
                inf.end();
            }
            b = out.toByteArray();
            strs = new String[nat()];
            for (int k = 0; k < strs.length; k++) {
                int n = nat();
                strs[k] = new String(b, i, n, java.nio.charset.StandardCharsets.UTF_8);
                i += n;
            }
        }

        int nat() {
            int v = 0, shift = 0;
            while (true) {
                int x = b[i++] & 0xFF;
                v |= (x & 0x7F) << shift;
                if (x < 0x80) {
                    return v;
                }
                shift += 7;
            }
        }

        /**
         * The next array: 32 bits, length << 3 | signed << 2 | log2(bytes of a number), and its numbers in
         * multiples of 4 bytes, little-endian. A char[], short[] or int[], copied without a loop here: this
         * runs before it is compiled.
         */
        Object next() {
            java.nio.ByteBuffer data = java.nio.ByteBuffer.wrap(b).order(java.nio.ByteOrder.LITTLE_ENDIAN);
            int head = data.getInt(i), n = head >>> 3;
            data.position(i + 4);
            i += 4 + ((n << (head & 3)) + 3 & ~3);
            switch (head & 7) {
                case 1 -> {
                    char[] out = new char[n];
                    data.asCharBuffer().get(out);
                    return out;
                }
                case 5 -> {
                    short[] out = new short[n];
                    data.asShortBuffer().get(out);
                    return out;
                }
                default -> {
                    int[] out = new int[n];
                    data.asIntBuffer().get(out);
                    return out;
                }
            }
        }

        /** The next array, whatever the size of its numbers. */
        int[] ints() {
            Object x = next();
            if (x instanceof int[] v) {
                return v;
            }
            int[] out = new int[java.lang.reflect.Array.getLength(x)];
            for (int k = 0; k < out.length; k++) {
                out[k] = x instanceof char[] c ? c[k] : ((short[]) x)[k];
            }
            return out;
        }

        boolean[] bools() {
            int[] x = ints();
            boolean[] out = new boolean[x.length];
            for (int k = 0; k < x.length; k++) {
                out[k] = x[k] != 0;
            }
            return out;
        }

        /** An array of strings, stored as indexes. */
        String[] strs() {
            int[] x = ints();
            String[] out = new String[x.length];
            for (int k = 0; k < x.length; k++) {
                out[k] = strs[x[k]];
            }
            return out;
        }
    }

    /** What the parse tables of all configurations share. */
    static final class TyShared {
        //@fx
        // How a token is read (TyParseTables.readStep): for each terminal with guarded occurrences, its
        // column in the rows, plus 1; the steps; and pairs of a hidden terminal, which stands for a guarded
        // occurrence, and the terminal of its token
        final int[] bases;
        final int[] steps;
        final int[] hidden;
        //@end
        final int[] prodLhs, prodLen;
        // For the limit of the depth of the values: by production where its entry is in nesting, plus 1. An entry
        // is 1 if the production adds a level, or 0, then how many symbols follow, of whose values it is the
        // largest depth. Without an entry (0) it is that of the symbol if there is only one, else it cannot grow with
        // the input and counts as 0
        final int[] prodNesting, nesting;
        final boolean[] prefer;
        final String[] termNames, ntNames, prodLhsNames;
        final String[][] prodRhs;
        // The rows of the action and goto tables, packed by row displacement: the entry of column c in the
        // row at b is in codes[b + c] if cols[b + c] == c. Actions: >= 0 shift, -1 accept, <= -2 reduce
        // (production = -code - 2); the production one past the last stands for actDefault of the state
        final TyActCol[] actCols;
        final TyActCode[] actCodes;
        final TyGotoCol[] gotoCols;
        final TyGotoCode[] gotoCodes;
        // The items of kernel k, (production, dot) pairs: kernelItems[2 * kernelOff[k]] .. kernelItems[2 * kernelOff[k + 1] - 1]
        final TyKernelOff[] kernelOff;
        final TyKernelItem[] kernelItems;
        // Records for syntax error messages (see tySyntaxError): where the list of the categories that a
        // state expects starts in cats, what was just read, +close / -close for bracket states, and for an
        // opening bracket the category in cats of what can come before the closing one
        final int[] errExpects;
        final String[] errCtx;
        final int[] errBracket;
        final int[] errInside;
        // Categories: the number of the name in catNames, the number of terminals, the terminals. A list
        // of them: its length, then where each starts in cats
        final int[] cats;
        final String[] catNames;
        // Repairs (empty with #[glr]): per terminal -1 (a repair never inserts it), -2 (it has no value),
        // -3 (it has one, which a repair with a value cannot make up) or the production of its value;
        // nonterminals a repair may insert, with the production of their value
        final int[] repairTerms;
        final int[][] repairNts;
        // #[repair]: whether to try a repair with a value; and whether a rule has the error symbol
        final boolean repair, recovers;
        // Per terminal: 1 an opening bracket, -1 a closing one, 0 none
        final int[] brackets;

        TyShared(TyReader r) {
            prodLhs = r.ints();
            prodLen = r.ints();
            prodNesting = r.ints();
            nesting = r.ints();
            prefer = r.bools();
            termNames = r.strs();
            ntNames = r.strs();
            prodLhsNames = r.strs();
            String[] rhs = r.strs();
            prodRhs = new String[prodLhs.length][];
            for (int k = 0, at = 0; k < prodRhs.length; k++) {
                prodRhs[k] = Arrays.copyOfRange(rhs, at, at + prodLen[k]);
                at += prodLen[k];
            }
            actCols = (TyActCol[]) r.next();
            actCodes = (TyActCode[]) r.next();
            gotoCols = (TyGotoCol[]) r.next();
            gotoCodes = (TyGotoCode[]) r.next();
            kernelOff = (TyKernelOff[]) r.next();
            kernelItems = (TyKernelItem[]) r.next();
            errExpects = r.ints();
            errCtx = r.strs();
            errBracket = r.ints();
            errInside = r.ints();
            cats = r.ints();
            catNames = r.strs();
            repairTerms = r.ints();
            int[] nts = r.ints();
            repairNts = new int[nts.length / 2][];
            for (int k = 0; k < repairNts.length; k++) {
                repairNts[k] = new int[] {nts[2 * k], nts[2 * k + 1]};
            }
            boolean[] flags = r.bools();
            repair = flags[0];
            recovers = flags[1];
            brackets = r.ints();
            //@fx
            bases = r.ints();
            steps = r.ints();
            hidden = r.ints();
            //@end
        }
    }

    /** The tables of one configuration. */
    static final class TyParseTables {
        final TyShared sh;
        final int nterms;
        // Of each state: where its rows are, its most frequent reduction, its kernel, its error record
        final TyActBase[] actBase;
        final TyActDefault[] actDefault;
        // The states from this one on only reduce, by actDefault, so the parser does it before it reads
        // the next token
        final int reducing;
        final TyGotoBase[] gotoBase;
        final TyStateKernel[] kernel;
        final TyStateError[] error;
        // GLR: actions besides the one in the table, by state * nterms + terminal
        final HashMap<Long, int[]> extra = new HashMap<>();
        // Those of sh
        final TyActCol[] actCols;
        final TyActCode[] actCodes;
        final TyGotoCol[] gotoCols;
        final TyGotoCode[] gotoCodes;
        //@fx
        // For each state and column of a terminal with guarded occurrences, where the step starts, or 0
        final int[] reads;
        final int width;
        //@end

        TyParseTables(TyShared sh, int reducing, TyReader r) {
            this.sh = sh;
            this.reducing = reducing;
            nterms = sh.termNames.length;
            actCols = sh.actCols;
            actCodes = sh.actCodes;
            gotoCols = sh.gotoCols;
            gotoCodes = sh.gotoCodes;
            actBase = (TyActBase[]) r.next();
            actDefault = (TyActDefault[]) r.next();
            gotoBase = (TyGotoBase[]) r.next();
            kernel = (TyStateKernel[]) r.next();
            error = (TyStateError[]) r.next();
            //@fx
            reads = r.ints();
            width = reads.length / Math.max(actBase.length, 1);
            //@end
            // Groups of a state, a terminal, the number of codes and the codes
            int[] x = r.ints();
            for (int k = 0; k < x.length; k += 3 + x[k + 2]) {
                extra.put((long) x[k] * nterms + x[k + 1], Arrays.copyOfRange(x, k + 3, k + 3 + x[k + 2]));
            }
        }

        /**
         * The token, or an ERROR token if its kind is not one of the grammar (a lexer of the user's own
         * can make one): the tables have no entries for it.
         */
        Token check(Token tok) {
            return tok.kind() >= 0 && tok.kind() < nterms ? tok : tyUnknown(tok);
        }

        static final int NONE = Integer.MIN_VALUE;

        /** The action of (state, term), or NONE. */
        int act(int state, int term) {
            int i = actBase[state] + term;
            if (actCols[i] != term) {
                return NONE;
            }
            int code = actCodes[i];
            return -code - 2 == sh.prodLen.length ? -actDefault[state] - 2 : code;
        }

        //@fx
        /**
         * What comes first when a token of terminal kind is the lookahead in this state. 0: it is plain. Else a
         * place in sh.steps: a 0 and the production of a reduction, or the number of guards to try and for
         * each twice its hidden terminal, plus 1 if it must be shown first that the stack can take it.
         */
        int readStep(int state, int kind) {
            int[] bases = sh.bases;
            return kind >= bases.length || bases[kind] == 0 ? 0 : reads[state * width + bases[kind] - 1];
        }

        /** The terminal of the token that kind stands for. */
        int base(int kind) {
            for (int k = 0; k < sh.hidden.length; k += 2) {
                if (sh.hidden[k] == kind) {
                    return sh.hidden[k + 1];
                }
            }
            return kind;
        }

        /** The terminals that a token may be read as: its own, then the hidden ones. */
        List<Integer> readings(int kind) {
            ArrayList<Integer> out = new ArrayList<>();
            out.add(kind);
            for (int k = 0; k < sh.hidden.length; k += 2) {
                if (sh.hidden[k + 1] == kind) {
                    out.add(sh.hidden[k]);
                }
            }
            return out;
        }

        //@end
        /** The goto of (state, nonterminal), or -1. */
        int gotoOrNone(int state, int nt) {
            int i = gotoBase[state] + nt;
            return gotoCols[i] == nt ? gotoCodes[i] : -1;
        }

        int gotoOf(int state, int nt) {
            int i = gotoBase[state] + nt;
            if (gotoCols[i] != nt) {
                throw new IllegalStateException("polypact: missing goto");
            }
            return gotoCodes[i];
        }

        /** The terminals with an action in the state, in increasing order. */
        int[] row(int state) {
            int n = 0;
            for (int k = 0; k < nterms; k++) {
                if (actCols[actBase[state] + k] == k) {
                    n++;
                }
            }
            int[] out = new int[n];
            n = 0;
            for (int k = 0; k < nterms; k++) {
                if (actCols[actBase[state] + k] == k) {
                    out[n++] = k;
                }
            }
            return out;
        }

        /** The symbol the state is entered on, "" for a start state. */
        String symbol(int state) {
            int k = kernel[state];
            for (int i = sh.kernelOff[k]; i < sh.kernelOff[k + 1]; i++) {
                int dot = sh.kernelItems[2 * i + 1];
                if (dot > 0) {
                    return sh.prodRhs[sh.kernelItems[2 * i]][dot - 1];
                }
            }
            return "";
        }

        int prodLen(int p) {
            return sh.prodLen[p];
        }

        int prodLhs(int p) {
            return sh.prodLhs[p];
        }
    }

    // ---------------- Lexing ----------------

    //@if kept
    /** A piece of the input that a {@code skip} with a name matched. The kind is a constant like those of tokens. */
    public record SkippedText(int kind, String text, Loc loc) {}

    /**
     * What the skips with names matched, in input order. {@code before} and {@code after} look it up by the
     * tokens around it.
     */
    public static final class SkippedList implements Iterable<SkippedText> {
        private final ArrayList<SkippedText> items = new ArrayList<>();
        // For each, where the token before it ends and the one after it starts
        private final ArrayList<int[]> gaps = new ArrayList<>();
        // The end of the last token, and how many of the gaps have both ends
        private int end = 0, closed = 0;

        /** All of it. */
        public List<SkippedText> items() {
            return Collections.unmodifiableList(items);
        }

        @Override
        public java.util.Iterator<SkippedText> iterator() {
            return items().iterator();
        }

        /** What was skipped right before loc, the location of a token or phrase: since the token before it. */
        public List<SkippedText> before(Loc loc) {
            return find(1, loc.start().offset());
        }

        /** What was skipped right after loc, the location of a token or phrase: up to the next token. */
        public List<SkippedText> after(Loc loc) {
            return find(0, loc.end().offset());
        }

        private List<SkippedText> find(int side, int offset) {
            int lo = 0, hi = gaps.size();
            while (lo < hi) {
                int mid = (lo + hi) >>> 1;
                if (gaps.get(mid)[side] < offset) {
                    lo = mid + 1;
                } else {
                    hi = mid;
                }
            }
            int to = lo;
            while (to < gaps.size() && gaps.get(to)[side] == offset) {
                to++;
            }
            return items().subList(lo, to);
        }

        void tyClear() {
            items.clear();
            gaps.clear();
            end = closed = 0;
        }

        void tyAdd(int kind, String text, Loc loc) {
            items.add(new SkippedText(kind, text, loc));
            gaps.add(new int[] {end, Integer.MAX_VALUE});
        }

        /** For each token. */
        void tyToken(Loc loc) {
            for (; closed < gaps.size(); closed++) {
                gaps.get(closed)[1] = loc.start().offset();
            }
            end = loc.end().offset();
        }
    }

    //@end
    //@if contexts
    /** Lexical contexts nested deeper than this are an error. */
    static final int TY_MAX_CONTEXTS = 10_000;

    /** A context that was entered, and where. */
    record TyContext(int context, Pos pos) {}

    /** The error at the end of the input, if it is inside a context with a name (else null). */
    static Token tyUnclosed(TyLexTables t, List<TyContext> stack, Pos pos) {
        for (int k = stack.size() - 1; k >= 0; k--) {
            TyContext c = stack.get(k);
            if (c.context == 0) {
                continue;
            }
            Loc loc = new Loc(pos, pos);
            String at = c.pos.line() + ":" + c.pos.col();
            String message = tyMsg("end of input inside {0}, which begins at {1}", tyText(t.contexts[c.context]), at);
            return new Token(1, tyError(loc, message, List.of(), "end of input"), loc, "");
        }
        return null;
    }

    //@end
    /** The lexers of all configurations, merged: they differ in the start state. */
    static final class TyLexTables {
        final TyLexClass[] byteClass;
        final int numClasses;
        // State 0 is dead
        final TyLexTrans[] trans;
        // 0: not accepting, 1: skip, else the terminal
        final TyLexAccept[] accept;
        final int start;
        //@if kept
        /** The first kind of a kept skip */
        int kinds;
        //@end
        //@if contexts
        // Of the codes in accept from specialFrom on: the kind, the code for tyConvertToken, and what
        // happens to the lexical context (0: nothing, 1: leave it, 2 + c: enter context c)
        int specialFrom;
        int[][] special;
        // By context: where its tokens start, and what messages call it ("" for main)
        int[] starts;
        String[] contexts;
        //@end

        private TyLexTables(TyLexClass[] byteClass, TyLexTrans[] trans, TyLexAccept[] accept, int start) {
            this.byteClass = byteClass;
            this.numClasses = trans.length / accept.length;
            this.trans = trans;
            this.accept = accept;
            this.start = start;
        }

        static TyLexTables[] load(TyReader r) {
            TyLexClass[] byteClass = (TyLexClass[]) r.next();
            TyLexTrans[] trans = (TyLexTrans[]) r.next();
            TyLexAccept[] accept = (TyLexAccept[]) r.next();
            int[] starts = r.ints();
            TyLexTables[] out = new TyLexTables[starts.length];
            for (int k = 0; k < out.length; k++) {
                out[k] = new TyLexTables(byteClass, trans, accept, starts[k]);
            }
            return out;
        }
        //@if modes

        //@if pieces
        static TyLexTables[] with(TyLexTables[] all, int kinds, int specialFrom, int[][] special, int[][] starts, String[] contexts) {
            //@else
            //@if contexts
        //@- static TyLexTables[] with(TyLexTables[] all, int specialFrom, int[][] special, int[][] starts, String[] contexts) {
            //@else
        //@- static TyLexTables[] with(TyLexTables[] all, int kinds) {
            //@end
            //@end
            for (int k = 0; k < all.length; k++) {
                TyLexTables t = all[k];
                //@if kept
                t.kinds = kinds;
                //@end
                //@if contexts
                t.specialFrom = specialFrom;
                t.special = special;
                t.starts = starts[k];
                t.contexts = contexts;
                //@end
            }
            return all;
        }
        //@end
    }

    /**
     * What lexing remembers. Matching the longest token may look far ahead for nothing: a comment that is
     * never closed is known to be none only at the end of the input. So that the next one does not do the
     * same again, what such a scan came through (every STEP bytes, a position and state after which no
     * token ended) is remembered, and a scan that comes there stops. So lexing is linear (Reps,
     * "Maximal-munch tokenization in linear time").
     */
    static final class TyFar {
        static final int STEP = 32;

        private final TyLexTables t;
        private final byte[] data;
        // The states at each multiple of STEP (null: nothing yet)
        private int[][] states;
        /** Up to where something is remembered. */
        int end = 0;
        /** What match found: the length (-1: nothing) and the accept code. */
        int len, acc;

        TyFar(TyLexTables t, byte[] data) {
            this.t = t;
            this.data = data;
        }

        private int step(int state, int i) {
            return t.trans[state * t.numClasses + t.byteClass[data[i] & 0xFF]];
        }

        private boolean seen(int i, int state) {
            int[] at = states[i / STEP];
            if (at != null) {
                for (int s : at) {
                    if (s == state) {
                        return true;
                    }
                }
            }
            return false;
        }

        /** The longest match from start on, as in tyLex, using and extending what is remembered. */
        //@if contexts
        void match(int first, int start) {
            int state = first, i = start, last = start, lastState = state;
            //@else
        //@- void match(int start) {
            //@- int state = t.start, i = start, last = start, lastState = state;
            //@end
            acc = 0;
            while (i < data.length) {
                state = step(state, i);
                if (state == 0) {
                    break;
                }
                i++;
                int a = t.accept[state];
                if (a != 0) {
                    last = i;
                    lastState = state;
                    acc = a;
                } else if (i % STEP == 0 && i < end && seen(i, state)) {
                    break;
                }
            }
            len = last > start ? last - start : -1;
            if (i - last <= 2 * STEP) {
                return;
            }
            if (states == null) {
                states = new int[data.length / STEP + 1][];
            }
            state = lastState;
            for (int j = last + 1; j < i; j++) {
                state = step(state, j - 1);
                if (j % STEP == 0) {
                    int[] at = states[j / STEP];
                    at = at == null ? new int[1] : java.util.Arrays.copyOf(at, at.length + 1);
                    at[at.length - 1] = state;
                    states[j / STEP] = at;
                }
            }
            end = Math.max(end, i);
        }
    }

    /** The position of data[end], if pos is that of data[start]. Offsets count the chars of a String. */
    static Pos tyAdvance(byte[] data, Pos pos, int start, int end) {
        int offset = pos.offset() + (end - start), line = pos.line(), col = pos.col();
        for (int i = start; i < end; i++) {
            byte b = data[i];
            if (b == '\n') {
                line++;
                col = 1;
            } else if (b >= 0) {
                col++;
            } else if ((b & 0xC0) == 0x80) {
                offset--;
            } else {
                col++;
                if ((b & 0xF8) == 0xF0) {
                    // Four bytes, two chars
                    offset++;
                }
            }
        }
        return new Pos(offset, line, col);
    }

    /** The text in UTF-8. A surrogate that is not one of a pair is U+FFFD ({@code getBytes} makes it a {@code ?}). */
    static byte[] tyUtf8(String text) {
        StringBuilder out = null;
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            if (!Character.isSurrogate(c)) {
                continue;
            }
            if (Character.isHighSurrogate(c) && i + 1 < text.length() && Character.isLowSurrogate(text.charAt(i + 1))) {
                i++;
                continue;
            }
            if (out == null) {
                out = new StringBuilder(text);
            }
            out.setCharAt(i, '\ufffd');
        }
        return (out == null ? text : out.toString()).getBytes(java.nio.charset.StandardCharsets.UTF_8);
    }

    //@if kept
    static List<Token> tyLex(TyLexTables t, String text, Externs x, SkippedList skips) {
        SkippedList skipped = skips == null ? new SkippedList() : skips;
        skipped.tyClear();
        //@else
    //@- static List<Token> tyLex(TyLexTables t, String text, Externs x) {
        //@end
        //@if contexts
        ArrayList<TyContext> stack = new ArrayList<>();
        // The start state of the innermost context
        int first = t.start;
        //@end
        //@if pieces
        // Of the kept skip that is being read: its kind (0: none), where it starts, and how many contexts
        // are around it
        int piece = 0, pieceDepth = 0;
        Pos pieceStart = START_POS;
        //@end
        byte[] data = tyUtf8(text);
        ArrayList<Token> out = new ArrayList<>();
        int n = data.length;
        Pos pos = START_POS;
        int next = 0;
        TyLexAccept[] accept = t.accept;
        TyLexTrans[] trans = t.trans;
        TyLexClass[] byteClass = t.byteClass;
        int nc = t.numClasses;
        TyFar far = new TyFar(t, data);
        while (next < n) {
            int start = next;
            //@if contexts
            int state = first, i = start;
            //@else
            //@- int state = t.start, i = start;
            //@end
            int lastLen = -1, lastAcc = 0;
            if (start < far.end) {
                // (Only far.match scans)
                i = n + 3 * TyFar.STEP;
            }
            while (i < n) {
                state = trans[state * nc + byteClass[data[i] & 0xFF]];
                if (state == 0) {
                    break;
                }
                i++;
                int a = accept[state];
                if (a != 0) {
                    lastLen = i - start;
                    lastAcc = a;
                }
            }
            if (i - start - lastLen > 2 * TyFar.STEP) {
                //@if contexts
                far.match(first, start);
                //@else
                //@- far.match(start);
                //@end
                lastLen = far.len;
                lastAcc = far.acc;
            }
            if (lastLen < 0) {
                // Lexical error: skip one character and hand an error token to the parser
                int b0 = data[start] & 0xFF;
                int w = b0 < 0x80 ? 1 : b0 >= 0xF0 ? 4 : b0 >= 0xE0 ? 3 : b0 >= 0xC0 ? 2 : 1;
                w = Math.min(w, n - start);
                next = start + w;
                Pos end = tyAdvance(data, pos, start, next);
                Loc loc = new Loc(pos, end);
                String chs = text.substring(pos.offset(), end.offset());
                String ch = tyPyRepr(chs);
                SyntaxError info = tyError(loc, tyMsg("unexpected character {0}", ch), List.of(), ch);
                out.add(new Token(1, info, loc, chs));
                //@if kept
                skipped.tyToken(loc);
                //@end
                pos = end;
                continue;
            }
            next = start + lastLen;
            Pos end = tyAdvance(data, pos, start, next);
            //@if modes
            int kind = lastAcc;
            //@end
            //@if contexts
            if (kind >= t.specialFrom) {
                int[] a = t.special[kind - t.specialFrom];
                kind = a[0];
                lastAcc = a[1];
                int step = a[2];
                //@if pieces
                if (kind >= t.kinds && step > 1) {
                    piece = kind;
                    pieceStart = pos;
                    pieceDepth = stack.size();
                }
                //@end
                if (step > 1) {
                    if (stack.size() == TY_MAX_CONTEXTS) {
                        // The rest of the input is not read
                        Loc loc = new Loc(pos, end);
                        String lexeme = text.substring(pos.offset(), end.offset());
                        String message = tyMsg("lexical contexts are nested too deeply (more than {0})", Integer.toString(TY_MAX_CONTEXTS));
                        out.add(new Token(1, tyError(loc, message, List.of(), tyPyRepr(lexeme)), loc, lexeme));
                        //@if kept
                        skipped.tyToken(loc);
                        //@end
                        stack.clear();
                        pos = tyAdvance(data, end, next, n);
                        break;
                    }
                    stack.add(new TyContext(step - 2, pos));
                } else if (step == 1 && !stack.isEmpty()) {
                    stack.remove(stack.size() - 1);
                }
                first = stack.isEmpty() ? t.start : t.starts[stack.get(stack.size() - 1).context];
                //@if pieces
                if (piece != 0) {
                    if (stack.size() == pieceDepth) {
                        skipped.tyAdd(piece, text.substring(pieceStart.offset(), end.offset()), new Loc(pieceStart, end));
                        piece = 0;
                    }
                    pos = end;
                    continue;
                }
                //@end
            }
            //@end
            //@if kept
            if (kind >= t.kinds) {
                skipped.tyAdd(kind, text.substring(pos.offset(), end.offset()), new Loc(pos, end));
                pos = end;
                continue;
            }
            //@end
            //@if modes
            if (kind > 1) {
                //@else
            //@- if (lastAcc > 1) {
                //@end
                String lexeme = text.substring(pos.offset(), end.offset());
                Loc loc = new Loc(pos, end);
                //@if kept
                skipped.tyToken(loc);
                //@end
                Object value;
                try {
                    value = tyConvertToken(lastAcc, lexeme, loc, x);
                } catch (TyActionFailure e) {
                    out.add(new Token(1, tyError(e.loc, e.getMessage(), List.of(), tyPyRepr(lexeme)), loc, lexeme));
                    pos = end;
                    continue;
                } catch (ActionError e) {
                    out.add(new Token(1, tyError(loc, tyText(e.getMessage()), List.of(), tyPyRepr(lexeme)), loc, lexeme));
                    pos = end;
                    continue;
                }
                //@if modes
                out.add(new Token(kind, value, loc, lexeme));
                //@else
                //@- out.add(new Token(lastAcc, value, loc, lexeme));
                //@end
            }
            pos = end;
        }
        //@if contexts
        Token unclosed = tyUnclosed(t, stack, pos);
        if (unclosed != null) {
            out.add(unclosed);
        }
        //@end
        //@if kept
        skipped.tyToken(new Loc(pos, pos));
        //@end
        out.add(new Token(0, null, new Loc(pos, pos), ""));
        return Collections.unmodifiableList(out);
    }

    // ---------------- Parsing (checkpoint style) ----------------

    static final class TyFrame {
        final int state;
        final Object value;
        final Loc loc;
        final TyFrame below;
        // There is no value: the phrase has a token made up to find more errors, or its action failed
        final boolean isVoid;
        // How deep the value is nested, if that is known to matter
        final int depth;
        //@fx
        // The states of the handlers after the step that made the frame (null in a trial)
        final TyStates states;
        //@end

        TyFrame(int state, Object value, Loc loc, TyFrame below) {
            //@fx
            this(state, value, loc, below, false, 0, null);
            //@plain
            //- this(state, value, loc, below, false, 0);
            //@end
        }

        //@fx
        TyFrame(int state, Object value, Loc loc, TyFrame below, boolean isVoid, int depth, TyStates states) {
            this.states = states;
        //@plain
        //- TyFrame(int state, Object value, Loc loc, TyFrame below, boolean isVoid, int depth) {
        //@end
            this.state = state;
            this.value = value;
            this.loc = loc;
            this.below = below;
            this.isVoid = isVoid;
            this.depth = depth;
        }
    }

    /**
     * How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each level, and
     * stacks are small in some threads.
     */
    static final int TY_MAX_DEPTH = 1000;

    static TyActionFailure tyNestedTooDeep(int max, Loc loc) {
        return new TyActionFailure(tyMsg("nested too deeply: more than {0} levels", Integer.toString(max)), loc);
    }

    /** The depth of the value that production p makes, of those of its symbols, which begin at base. */
    static int tyDepth(TyParseTables t, int p, int[] depths, int base) {
        int k = t.sh.prodNesting[p];
        if (k == 0) {
            return t.prodLen(p) == 1 ? depths[base] : 0;
        }
        int[] nesting = t.sh.nesting;
        int depth = 0;
        for (int end = k + nesting[k], i = k; i < end; i++) {
            depth = Math.max(depth, depths[base + nesting[i + 1]]);
        }
        return depth + nesting[k - 1];
    }

    /** Number of tokens that must be shifted after an error before a new error is reported (as in yacc). */
    static final int TY_ERR_SHIFTS = 3;

    /** How many errors a parse finds before it stops, unless the caller says so. */
    static final int TY_MAX_ERRORS = 100;

    static final class TyErrList {
        final SyntaxError info;
        final TyErrList rest;
        /** How many there are, with this one. */
        final int count;

        TyErrList(SyntaxError info, TyErrList rest) {
            this.info = info;
            this.rest = rest;
            count = count(rest) + 1;
        }

        static int count(TyErrList e) {
            return e == null ? 0 : e.count;
        }

        static List<SyntaxError> list(TyErrList e) {
            ArrayList<SyntaxError> out = new ArrayList<>();
            for (; e != null; e = e.rest) {
                out.add(e.info);
            }
            Collections.reverse(out);
            return Collections.unmodifiableList(out);
        }
    }

    /** One stack entry: the LR state, the grammar symbol it was entered on, its value and location. */
    public record StackElement(int state, String symbol, Object value, Loc loc) {}

    /** An LR(0) item: production number and dot position. */
    public record LrItem(int production, int dot, String lhs, List<String> rhs) {
        @Override
        public String toString() {
            ArrayList<String> parts = new ArrayList<>(rhs.subList(0, dot));
            parts.add(".");
            parts.addAll(rhs.subList(dot, rhs.size()));
            return lhs + " -> " + String.join(" ", parts);
        }
    }

    /** The parser state. It is immutable, so a saved Env can be resumed at any time. */
    public static final class Env {
        final TyParseTables tables;
        final TyFrame top;
        final Token lookahead;
        final Externs externs;
        final int errShifts;
        // The brackets opened in the tokens that recovery dropped since the error symbol was shifted
        final int nest;
        final TyErrList errors;
        final int maxDepth;

        //@fx
        // The states of the handlers
        final TyStates states;
        // The terminal as which the lookahead is read (-1: that is not decided yet)
        final int read;
        // The parser before the first reduction that it made only because guarded readings of the lookahead
        // make it: if the token turns out to be plain, the error is about this state
        final Env before;

        Env(TyParseTables tables, TyFrame top, Token lookahead, Externs externs, int errShifts, int nest, TyErrList errors, int maxDepth,
            TyStates states, int read, Env before) {
            this.states = states;
            this.read = read;
            this.before = before;
        //@plain
        //- Env(TyParseTables tables, TyFrame top, Token lookahead, Externs externs, int errShifts, int nest, TyErrList errors, int maxDepth) {
        //@end
            this.tables = tables;
            this.top = top;
            this.lookahead = lookahead;
            this.externs = externs;
            this.errShifts = errShifts;
            this.nest = nest;
            this.errors = errors;
            this.maxDepth = maxDepth;
        }

        Env with(TyFrame top, Token la, int errShifts, int nest, TyErrList errors) {
            //@fx
            return new Env(tables, top, la, externs, errShifts, nest, errors, maxDepth, states, read, before);
            //@plain
            //- return new Env(tables, top, la, externs, errShifts, nest, errors, maxDepth);
            //@end
        }

        Env withLookahead(Token la) {
            return with(top, la, errShifts, nest, errors);
        }

        Env withErrors(TyErrList errors) {
            return with(top, lookahead, errShifts, nest, errors);
        }

        /** With one more frame, on below, which is a part of the stack. */
        Env push(int state, Object value, Loc loc, TyFrame below, boolean isVoid) {
            return push(state, value, loc, below, isVoid, 0);
        }

        Env push(int state, Object value, Loc loc, TyFrame below, boolean isVoid, int depth) {
            //@fx
            TyFrame f = new TyFrame(state, value, loc, below, isVoid, depth, states);
            //@plain
            //- TyFrame f = new TyFrame(state, value, loc, below, isVoid, depth);
            //@end
            return with(f, lookahead, errShifts, nest, errors);
        }

        //@fx
        /**
         * With top as the stack and the states of that frame, and nothing decided about the lookahead: what has
         * been dropped from the stack has no effects.
         */
        Env unread(TyFrame top) {
            return new Env(tables, top, lookahead, externs, errShifts, nest, errors, maxDepth, top.states, -1, null);
        }

        Env reading(TyStates states, int read, Env before) {
            return new Env(tables, top, lookahead, externs, errShifts, nest, errors, maxDepth, states, read, before);
        }

        /** The states of the handlers. */
        public TyStates states() {
            return states;
        }

        //@plain
        //- Env unread(TyFrame top) {
        //-     return with(top, lookahead, errShifts, nest, errors);
        //- }
        //-
        //@end
        /** The current LR state. */
        public int state() {
            return top.state;
        }

        /** The token being decided on, if any. */
        public Optional<Token> lookahead() {
            return Optional.ofNullable(lookahead);
        }

        /** The errors reported so far, in input order. */
        public List<SyntaxError> errors() {
            return TyErrList.list(errors);
        }

        /** The names of the terminals that are acceptable now (excluding error). */
        public List<String> expectedTokens() {
            //@fx
            return tyNames(tables, tyNamed(tables, tyExpected(this)));
            //@plain
            //- return tyNames(tables, tyExpected(this));
            //@end
        }

        /**
         * Whether feeding terminal kind leads to a shift (or accept). True also if that is not known
         * after 1000 reductions.
         //@fx
         * Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits.
         //@end
         */
        public boolean acceptable(int kind) {
            //@fx
            return kind >= 0 && kind < tables.nterms && tables.readings(kind).stream().anyMatch(k -> tyFeed(tables, top, k) != null);
            //@plain
            //- return kind >= 0 && kind < tables.nterms && tyFeed(tables, top, kind) != null;
            //@end
        }

        /** The top of the stack, or empty if the stack holds only the start state. */
        public Optional<StackElement> top() {
            if (top.below == null) {
                return Optional.empty();
            }
            return Optional.of(new StackElement(top.state, tables.symbol(top.state), top.value, top.loc));
        }

        /** This state with the top stack entry removed, or empty if the stack holds only the start state. */
        public Optional<Env> pop() {
            if (top.below == null) {
                return Optional.empty();
            }
            return Optional.of(unread(top.below));
        }

        /** The stack entries from bottom to top (the start state is not included). */
        public List<StackElement> stack() {
            ArrayList<StackElement> out = new ArrayList<>();
            for (TyFrame f = top; f.below != null; f = f.below) {
                out.add(new StackElement(f.state, tables.symbol(f.state), f.value, f.loc));
            }
            Collections.reverse(out);
            return Collections.unmodifiableList(out);
        }

        /** The kernel LR(0) items of a state; a negative state means the current one. */
        public List<LrItem> items(int state) {
            if (state < 0) {
                state = top.state;
            }
            ArrayList<LrItem> out = new ArrayList<>();
            int kernel = tables.kernel[state];
            TyKernelItem[] its = tables.sh.kernelItems;
            for (int k = tables.sh.kernelOff[kernel]; k < tables.sh.kernelOff[kernel + 1]; k++) {
                LrItem full = production(its[2 * k]);
                out.add(new LrItem(full.production(), its[2 * k + 1], full.lhs(), full.rhs()));
            }
            return Collections.unmodifiableList(out);
        }

        /** A production as a completed item (the dot at the end), e.g. that of AboutToReduce. */
        public LrItem production(int p) {
            List<String> rhs = List.of(tables.sh.prodRhs[p]);
            return new LrItem(p, rhs.size(), tables.sh.prodLhsNames[p], rhs);
        }
    }

    /** One step of the parser. */
    public sealed interface Checkpoint permits InputNeeded, Shifting, AboutToReduce, HandlingError, Accepted, Rejected {}

    /** The parser needs the next token (see offer). */
    public record InputNeeded(Env env) implements Checkpoint {
        /** This parser with another limit of how deep values may be nested, as {@code ParseOptions.maxDepth}. */
        public InputNeeded withMaxDepth(int maxDepth) {
            Env e = env;
            int max = maxDepth > 0 ? maxDepth : TY_MAX_DEPTH;
            //@fx
            return new InputNeeded(new Env(e.tables, e.top, e.lookahead, e.externs, e.errShifts, e.nest, e.errors, max, e.states, e.read, e.before));
            //@plain
            //- return new InputNeeded(new Env(e.tables, e.top, e.lookahead, e.externs, e.errShifts, e.nest, e.errors, max));
            //@end
        }

        /** Feeds the next token. */
        public Checkpoint offer(Token token) {
            return tyOffer(env, env.tables.check(token));
        }
    }

    static Checkpoint tyOffer(Env env, Token tok) {
        Env e = env.withLookahead(tok);
        //@fx
        e = e.reading(e.states, -1, null);
        //@end
        if (tok.kind() == 1) {
            // An error token from the lexer has already been diagnosed: record it as is
            e = e.withErrors(new TyErrList(tyTokenError(tok), e.errors));
        }
        return tyDecide(e);
    }

    //@fx
    /** Offers a token that a repair makes up: it is plain, whatever its guards say. */
    static Checkpoint tyOfferPlain(Env env, Token tok) {
        return tyDecide(env.withLookahead(tok).reading(env.states, tok.kind(), null));
    }

    /**
     * Decides how to read the lookahead: by the first guard that is true, or plainly. The parser after that, as
     * an Env, or a Checkpoint if something else comes first: a reduction, which the token causes whichever way it is
     * read, or the error of a guard.
     */
    static Object tyRead(Env env) {
        if (env.read >= 0) {
            return env;
        }
        Token la = env.lookahead;
        TyParseTables t = env.tables;
        int at = t.readStep(env.top.state, la.kind());
        if (at == 0) {
            return env.reading(env.states, la.kind(), env.before);
        }
        int[] steps = t.sh.steps;
        int n = steps[at];
        if (n == 0) {
            boolean first = env.before == null && t.act(env.top.state, la.kind()) == TyParseTables.NONE;
            return new AboutToReduce(first ? env.reading(env.states, -1, env) : env, steps[at + 1]);
        }
        TyHost x = new TyHost(env.externs, env.states);
        int read = la.kind();
        for (int i = at + 1; i <= at + n; i++) {
            int k = steps[i] / 2;
            if (steps[i] % 2 == 1 && tyFeed(t, env.top, k, -1) == null) {
                continue;
            }
            SyntaxError info;
            try {
                if (!tyGuard(k, la.value(), la.loc(), x)) {
                    continue;
                }
                read = k;
                break;
            } catch (TyActionFailure e) {
                info = tyError(e.loc, e.getMessage(), List.of(), "");
            } catch (ActionError e) {
                info = tyError(la.loc(), tyText(e.getMessage()), List.of(), "");
            }
            return new HandlingError(env, Optional.of(info), info, 0, -1, false);
        }
        return env.reading(x.states(), read, env.before);
    }

    /**
     * The terminals of kinds that a message or a list of expected tokens names: a hidden one adds nothing where its
     * token is expected too, and several may have the same name.
     */
    static ArrayList<Integer> tyNamed(TyParseTables t, List<Integer> kinds) {
        ArrayList<Integer> named = new ArrayList<>();
        java.util.HashSet<String> names = new java.util.HashSet<>();
        for (int k : kinds) {
            int base = t.base(k);
            if ((base == k || !kinds.contains(base)) && names.add(t.sh.termNames[k])) {
                named.add(k);
            }
        }
        return named;
    }

    //@end
    /** A token (or the error symbol) is about to be shifted. */
    public record Shifting(Env before, Env after) implements Checkpoint {
        /** Continues after the shift. */
        public Checkpoint resume() {
            return tyDecide(after);
        }
    }

    /** A production is about to be reduced. */
    public record AboutToReduce(Env env, int production) implements Checkpoint {
        /** Performs the reduction. */
        public Checkpoint resume() {
            SyntaxError info;
            try {
                return tyDecide(tyReduce(env, production));
            } catch (TyActionFailure e) {
                info = tyError(e.loc, e.getMessage(), List.of(), "");
            } catch (ActionError e) {
                info = tyError(tyRhsLoc(env, production), tyText(e.getMessage()), List.of(), "");
            }
            return new HandlingError(env, Optional.of(info), info, env.tables.prodLen(production), production, false);
        }
    }

    /**
     * An error was detected; resume performs yacc-style recovery. {@code error} is the error this
     * step reports, or empty when the report is suppressed (fewer than 3 tokens shifted since the
     * previous error) or was already made by the lexer.
     */
    public static final class HandlingError implements Checkpoint {
        final Env env;
        final Optional<SyntaxError> error;
        // value of the error symbol to shift
        final SyntaxError info;
        // number of stack entries to drop first (the right-hand side of a failed action)
        final int pop;
        // The production whose action failed (-1: none did)
        final int reduce;
        // the lookahead is a lexer error token: consume it rather than keep it
        final boolean consume;

        HandlingError(Env env, Optional<SyntaxError> error, SyntaxError info, int pop, int reduce, boolean consume) {
            this.env = env;
            this.error = error;
            this.info = info;
            this.pop = pop;
            this.reduce = reduce;
            this.consume = consume;
        }

        public Env env() {
            return env;
        }

        public Optional<SyntaxError> error() {
            return error;
        }

        /** Performs one round of error recovery. */
        public Checkpoint resume() {
            Env closed = tyLeave(this);
            return closed != null ? tyDecide(closed) : tyRecover(this);
        }
    }

    /** The input was accepted. */
    //@fx
    public record Accepted(Object value, List<SyntaxError> errors, TyStates states) implements Checkpoint {}
    //@plain
    //- public record Accepted(Object value, List<SyntaxError> errors) implements Checkpoint {}
    //@end

    /** Recovery failed; {@code error} is the first reported error. */
    public record Rejected(SyntaxError error, List<SyntaxError> errors) implements Checkpoint {}

    static InputNeeded tyStart(TyParseTables t, int state, TyCx x) {
        //@fx
        TyStates states = x.states();
        return new InputNeeded(new Env(t, new TyFrame(state, null, NO_LOC, null, false, 0, states), null, x.x, 0, 0, null, TY_MAX_DEPTH, states, -1, null));
        //@plain
        //- return new InputNeeded(new Env(t, new TyFrame(state, null, NO_LOC, null), null, x, 0, 0, null, TY_MAX_DEPTH));
        //@end
    }

    static Token tyUnknown(Token tok) {
        SyntaxError e = tyError(tok.loc(), tyMsg("unknown token kind {0}", Integer.toString(tok.kind())), List.of(), tyPyRepr(tok.text()));
        return new Token(1, e, tok.loc(), tok.text());
    }

    static SyntaxError tyTokenError(Token tok) {
        if (tok.value() instanceof SyntaxError e) {
            return e;
        }
        return tyError(tok.loc(), tyText("invalid token"), List.of(), tyPyRepr(tok.text()));
    }

    /**
     * The reductions one terminal may cause when it is only tried. With more, it counts as taken: an
     * error must not cost a walk down a stack as deep as the input is long for each terminal.
     */
    static final int TY_TRIAL_STEPS = 1000;

    /** Runs the reductions terminal kind causes and shifts it, on states only; null if kind is an error there. */
    static TyFrame tyFeed(TyParseTables t, TyFrame top, int kind) {
        return tyFeed(t, top, kind, TY_TRIAL_STEPS);
    }

    /** The same with another limit than TY_TRIAL_STEPS (-1: none). */
    static TyFrame tyFeed(TyParseTables t, TyFrame top, int kind, int most) {
        for (int steps = 0;; steps++) {
            int code = t.act(top.state, kind);
            if (code == TyParseTables.NONE) {
                return null;
            }
            if (code == -1) {
                return top;
            }
            if (code >= 0) {
                return new TyFrame(code, null, top.loc, top);
            }
            if (steps == most) {
                return top;
            }
            int p = -code - 2;
            TyFrame f = top;
            for (int i = t.prodLen(p); i > 0; i--) {
                f = f.below;
            }
            top = new TyFrame(t.gotoOf(f.state, t.prodLhs(p)), null, f.loc, f);
        }
    }

    static Checkpoint tyDecide(Env env) {
        Token la = env.lookahead;
        TyParseTables t = env.tables;
        // Right after a recovery the token is read first: if the action fails, that token is discarded,
        // so recovery comes to an end
        if (env.top.state >= t.reducing && (la != null || env.errShifts < TY_ERR_SHIFTS)) {
            return new AboutToReduce(env, t.actDefault[env.top.state]);
        }
        if (la == null) {
            return new InputNeeded(env);
        }
        //@fx
        Object r = tyRead(env);
        if (r instanceof Checkpoint cp) {
            return cp;
        }
        env = (Env) r;
        int code = t.act(env.top.state, env.read);
        //@plain
        //- int code = t.act(env.top.state, la.kind());
        //@end
        if (code == TyParseTables.NONE) {
            if (la.kind() == 1) {
                return new HandlingError(env, Optional.empty(), tyTokenError(la), 0, -1, true);
            }
            SyntaxError info = tySyntaxError(env);
            if (env.errShifts == 0) {
                return new HandlingError(env, Optional.of(info), info, 0, -1, false);
            }
            // Suppressed: the error symbol keeps carrying the most recently reported error
            SyntaxError last = env.errors != null ? env.errors.info : info;
            return new HandlingError(env, Optional.empty(), last, 0, -1, false);
        }
        if (code >= 0) {
            Object value;
            int n = env.errShifts;
            if (la.kind() == 1) {
                value = tyTokenError(la);
                n = TY_ERR_SHIFTS;
            } else {
                value = la.value();
                if (n > 0) {
                    n--;
                }
            }
            Env after = env.push(code, value, la.loc(), env.top, false);
            return new Shifting(env, after.with(after.top, null, n, env.nest, env.errors));
        }
        if (code == -1) {
            //@fx
            return new Accepted(env.top.value, env.errors(), env.states);
            //@plain
            //- return new Accepted(env.top.value, env.errors());
            //@end
        }
        return new AboutToReduce(env, -code - 2);
    }

    /** The production of the only action of a state that can only reduce by one production, or -1. */
    static int tyOnlyReduction(TyParseTables t, int state) {
        int prod = -1;
        for (int k : t.row(state)) {
            int code = t.act(state, k);
            if (code > -2 || (prod >= 0 && -code - 2 != prod)) {
                return -1;
            }
            prod = -code - 2;
        }
        return prod;
    }

    /** Whether terminal {@code kind} is in the category that starts at {@code at} in cats. */
    static boolean tyInCategory(TyParseTables t, int at, int kind) {
        int[] cats = t.sh.cats;
        for (int i = 0; i < cats[at + 1]; i++) {
            if (cats[at + 2 + i] == kind) {
                return true;
            }
        }
        return false;
    }

    /**
     * Recovery drops tokens until one fits, but not past the end of what has the error. If the token closes
     * the brackets around it, what has the error goes, and the parser continues inside the brackets without
     * it. If the token cannot be in these brackets, they were not closed, and the parser continues where it
     * takes the token outside of them, after an error symbol in place of what has the brackets if it takes one
     * there. Null if this is not so.
     */
    static Env tyLeave(HandlingError h) {
        Env e = h.env;
        TyParseTables t = e.tables;
        if (e.lookahead == null || h.consume || h.pop > 0 || h.error.isPresent() || e.errShifts != TY_ERR_SHIFTS || e.nest > 0) {
            return null;
        }
        int kind = e.lookahead.kind();
        boolean closes = t.sh.brackets[kind] == -1;
        if (!closes && !t.sh.recovers) {
            return null;
        }
        TyLrTrial trial = new TyLrTrial(t, TY_TRIAL_STEPS);
        ArrayDeque<Integer> closed = new ArrayDeque<>();
        // Whether the parser is outside of the brackets around the error
        boolean left = false;
        Pos start = e.top.loc.start();
        Pos end = e.top.loc.end();
        for (TyFrame top = e.top.below; top != null && trial.budget > 0; top = top.below) {
            trial.budget--;
            if (closes && trial.step(top, kind) != 2) {
                return e.unread(top);
            }
            if (closes || left) {
                int code = t.act(top.state, 1);
                if (code != TyParseTables.NONE && code >= 0 && trial.step(new TyFrame(code, null, top.loc, top), kind) != 2) {
                    return e.unread(top).push(code, h.info, new Loc(start, end), top, false);
                }
            }
            int r = t.error[top.state];
            int b = t.sh.errBracket[r];
            if (b < 0) {
                closed.push(-b);
            } else if (b > 0 && !closed.isEmpty() && closed.peek() == b) {
                closed.pop();
            } else if (b > 0) {
                if (!closed.isEmpty() || !t.sh.recovers || b == kind || tyInCategory(t, t.sh.errInside[r], kind)) {
                    return null;
                }
                left = true;
            }
            if (top.loc.start().offset() < start.offset()) {
                start = top.loc.start();
            }
            if (top.loc.end().offset() > end.offset()) {
                end = top.loc.end();
            }
        }
        return null;
    }

    /** One round of recovery. Without a state that can shift error the input is rejected. */
    static Checkpoint tyRecover(HandlingError h) {
        TyErrList[] errors = new TyErrList[1];
        Shifting s = tyTryRecover(h, errors);
        if (s != null) {
            return s;
        }
        List<SyntaxError> errs = TyErrList.list(errors[0]);
        return new Rejected(errs.isEmpty() ? h.info : errs.get(0), errs);
    }

    /**
     * yacc-style recovery: pop to a state that can shift error, then shift it (as every runtime does). If
     * there is none, it returns null, with the errors in {@code rejected[0]}.
     */
    static Shifting tyTryRecover(HandlingError h, TyErrList[] rejected) {
        Env e = h.env;
        TyParseTables t = e.tables;
        TyErrList errors = e.errors;
        if (h.error.isPresent()) {
            errors = new TyErrList(h.error.get(), errors);
        }
        Pos[] span = new Pos[2];
        java.util.function.Consumer<Loc> cover = l -> {
            if (span[0] == null || l.start().offset() < span[0].offset()) {
                span[0] = l.start();
            }
            if (span[1] == null || l.end().offset() > span[1].offset()) {
                span[1] = l.end();
            }
        };
        TyFrame top = e.top;
        for (int i = 0; i < h.pop; i++) {
            cover.accept(top.loc);
            top = top.below;
        }
        Token la = e.lookahead;
        int nest = 0;
        if (la != null) {
            cover.accept(la.loc());
            if (h.consume) {
                la = null;
            } else if (e.errShifts == TY_ERR_SHIFTS) {
                // Recovery just happened and this token still does not fit: discard it
                if (la.kind() == 0) {
                    rejected[0] = errors;
                    return null;
                }
                nest = Math.max(e.nest + t.sh.brackets[la.kind()], 0);
                la = null;
            }
        }
        boolean popped = false;
        int code;
        while (true) {
            int c = t.act(top.state, 1);
            if (c != TyParseTables.NONE && c >= 0) {
                code = c;
                break;
            }
            int red = popped ? -1 : tyOnlyReduction(t, top.state);
            if (red >= 0) {
                // Default reduction: the state can only reduce, so finish that phrase instead of discarding it
                try {
                    top = tyReduce(e.unread(top), red).top;
                } catch (TyActionFailure | ActionError x) {
                    SyntaxError info = x instanceof TyActionFailure f
                        ? tyError(f.loc, f.getMessage(), List.of(), "")
                        : tyError(tyRhsLoc(e.unread(top), red), tyText(x.getMessage()), List.of(), "");
                    errors = new TyErrList(info, errors);
                    for (int i = t.prodLen(red); i > 0; i--) {
                        cover.accept(top.loc);
                        top = top.below;
                    }
                    popped = true;
                }
                continue;
            }
            if (top.below == null) {
                rejected[0] = errors;
                return null;
            }
            cover.accept(top.loc);
            top = top.below;
            popped = true;
        }
        if (span[0] == null) {
            span[0] = top.loc.end();
            span[1] = top.loc.end();
        }
        Env after = e.unread(top).push(code, h.info, new Loc(span[0], span[1]), top, false);
        return new Shifting(e, after.with(after.top, la, TY_ERR_SHIFTS, nest, errors));
    }

    static Loc tyRhsLoc(Env env, int prod) {
        TyFrame f = env.top;
        Pos end = f.loc.end();
        Pos start = end;
        for (int i = env.tables.prodLen(prod); i > 0; i--) {
            if (!tyIsEmpty(f.loc)) {
                start = f.loc.start();
            }
            f = f.below;
        }
        return new Loc(start, end);
    }

    static Env tyReduce(Env env, int prod) {
        TyParseTables t = env.tables;
        int n = t.prodLen(prod);
        Object[] vals = new Object[n];
        Loc[] locs = new Loc[n];
        int[] depths = new int[n];
        TyFrame f = env.top;
        boolean isVoid = false;
        for (int i = n - 1; i >= 0; i--) {
            vals[i] = f.value;
            locs[i] = f.loc;
            depths[i] = f.depth;
            isVoid |= f.isVoid;
            f = f.below;
        }
        Loc loc = n > 0 ? tyCovered(locs, 0, n) : new Loc(f.loc.end(), f.loc.end());
        // The action does not run without the values
        int depth = isVoid ? 0 : tyDepth(t, prod, depths, 0);
        if (depth > env.maxDepth) {
            throw tyNestedTooDeep(env.maxDepth, loc);
        }
        //@fx
        TyHost x = new TyHost(env.externs, env.states);
        Object value = isVoid ? null : tyAction(prod, vals, locs, 0, loc, x);
        env = env.reading(x.states(), env.read, env.before);
        //@plain
        //- Object value = isVoid ? null : tyAction(prod, vals, locs, 0, loc, env.externs);
        //@end
        return env.push(t.gotoOf(f.state, t.prodLhs(prod)), value, loc, f, isVoid, depth);
    }

    /** The parser after a reduction whose action failed: it goes on without the value. */
    static Env tyReduceVoid(HandlingError h) {
        Env e = h.env;
        //@fx
        e = e.reading(e.top.states, e.read, e.before);
        //@end
        TyParseTables t = e.tables;
        TyFrame f = e.top;
        for (int i = t.prodLen(h.reduce); i > 0; i--) {
            f = f.below;
        }
        e = e.push(t.gotoOf(f.state, t.prodLhs(h.reduce)), null, tyRhsLoc(e, h.reduce), f, true);
        return h.error.isPresent() ? e.withErrors(new TyErrList(h.error.get(), e.errors)) : e;
    }

    /**
     * The terminals of the state's row that the parser would take with this stack, but for error: a
     * lookahead of a reduction may be an error after it, since a state serves several contexts.
     */
    static ArrayList<Integer> tyExpected(Env env) {
        ArrayList<Integer> kinds = new ArrayList<>();
        for (int k : env.tables.row(env.top.state)) {
            if (k != 1 && tyFeed(env.tables, env.top, k) != null) {
                kinds.add(k);
            }
        }
        return kinds;
    }

    static List<String> tyNames(TyParseTables t, List<Integer> kinds) {
        ArrayList<String> names = new ArrayList<>();
        for (int k : kinds) {
            names.add(t.sh.termNames[k]);
        }
        return Collections.unmodifiableList(names);
    }

    /** With more alternatives than this, a message does not name what is expected. */
    static final int TY_MAX_ALTERNATIVES = 8;

    /** What a state expects as a message says it ("": nothing), and whether that is a single category. */
    record TyExpects(String desc, boolean single) {}

    /**
     * What the states {@code at} expect, whose terminals are {@code kinds}. A category stands for its terminals
     * only if all of them are in {@code kinds}; the others are named if they are in {@code named}.
     */
    static TyExpects tyDescribe(TyParseTables t, List<Integer> at, List<Integer> kinds, List<Integer> named) {
        ArrayList<String> names = new ArrayList<>();
        ArrayList<Integer> rest = new ArrayList<>(named);
        java.util.HashSet<Integer> covered = new java.util.HashSet<>();
        int[] cats = t.sh.cats;
        ArrayList<Integer> list = new ArrayList<>();
        for (int s : at) {
            int i = t.sh.errExpects[t.error[s]];
            for (int j = 1; j <= cats[i]; j++) {
                list.add(cats[i + j]);
            }
        }
        for (int c : list) {
            ArrayList<Integer> terms = new ArrayList<>();
            for (int j = 0; j < cats[c + 1]; j++) {
                terms.add(cats[c + 2 + j]);
            }
            if (!kinds.containsAll(terms) || !covered.addAll(terms)) {
                continue;
            }
            rest.removeAll(terms);
            String name = t.sh.catNames[cats[c]];
            if (!names.contains(name)) {
                names.add(name);
            }
        }
        boolean single = names.size() == 1 && rest.isEmpty();
        names.addAll(tyNames(t, rest));
        int n = names.size();
        if (n == 0 || n > TY_MAX_ALTERNATIVES) {
            return new TyExpects("", false);
        }
        String desc = tyText(names.get(0));
        for (int i = 1; i < n; i++) {
            desc = tyMsg(i + 1 < n ? "{0}, {1}" : "{0} or {1}", desc, tyText(names.get(i)));
        }
        return new TyExpects(desc, single);
    }

    /** The message about a token where desc ("": too much to say) is expected after ctx. */
    static String tyUnexpected(String desc, String ctx, String found) {
        ctx = tyQuote(ctx);
        if (desc.isEmpty()) {
            return ctx.isEmpty() ? tyMsg("unexpected {0}", found) : tyMsg("unexpected {0} after {1}", found, ctx);
        }
        return ctx.isEmpty() ? tyMsg("expected {0}, found {1}", desc, found) : tyMsg("expected {0} after {1}, found {2}", desc, ctx, found);
    }

    static SyntaxError tySyntaxError(Env env) {
        //@fx
        env = env.before != null ? env.before : env;
        //@end
        Token la = env.lookahead;
        TyParseTables t = env.tables;
        int s = env.top.state, r = t.error[s];
        String found = la.kind() == 0 ? "end of input" : t.sh.termNames[la.kind()];
        ArrayList<Integer> kinds = tyExpected(env);
        //@fx
        ArrayList<Integer> named = tyNamed(t, kinds);
        //@plain
        //- ArrayList<Integer> named = kinds;
        //@end
        TyExpects expects = tyDescribe(t, List.of(s), kinds, named);
        // Tokens whose insertion would let the parser take the lookahead
        ArrayList<Integer> fits = new ArrayList<>();
        for (int k : kinds) {
            if (k > 1) {
                TyFrame f = tyFeed(t, env.top, k);
                if (f != null && tyFeed(t, f, la.kind()) != null) {
                    fits.add(k);
                }
            }
        }
        String msg;
        if (expects.single() || fits.size() != 1) {
            msg = tyUnexpected(expects.desc(), t.sh.errCtx[r], tyText(found));
        } else if (la.kind() == 0) {
            msg = tyMsg("expected {0} at end of input", tyText(t.sh.termNames[fits.get(0)]));
        } else {
            msg = tyMsg("expected {0} before {1}", tyText(t.sh.termNames[fits.get(0)]), tyText(found));
        }
        // The innermost unclosed bracket, if inserting its closing bracket would fix the error
        ArrayList<Integer> pending = new ArrayList<>();
        for (TyFrame fr = env.top; fr.below != null; fr = fr.below) {
            int b = t.sh.errBracket[t.error[fr.state]];
            if (b < 0) {
                pending.add(-b);
            } else if (b > 0) {
                if (!pending.isEmpty()) {
                    int c = pending.remove(pending.size() - 1);
                    if (c != b) {
                        break;
                    }
                    continue;
                }
                for (int k : fits) {
                    if (k == b) {
                        msg = tyMsg("{0}; {1} at {2} has no matching {3}", msg, tyText(t.symbol(fr.state)), fr.loc.start().toString(), tyText(t.sh.termNames[b]));
                    }
                }
                break;
            }
        }
        return tyError(la.loc(), msg, tyNames(t, named), found);
    }

    /** The token cursor and the result of the fast loop. */
    /** The tokens, with EOF after them if the caller left it out. */
    static List<Token> tyEnded(List<Token> tokens) {
        int n = tokens.size();
        if (n > 0 && tokens.get(n - 1).kind() == 0) {
            return tokens;
        }
        Pos end = n == 0 ? NO_LOC.end() : tokens.get(n - 1).loc().end();
        ArrayList<Token> out = new ArrayList<>(tokens);
        out.add(new Token(0, null, new Loc(end, end), ""));
        return out;
    }

    static final class TyCursor {
        final TyParseTables t;
        final Token[] toks;
        // The number of tokens read
        int i;
        //@fx
        // Whether tyFast stopped at an error
        boolean failed;
        //@plain
        //- // At the first error: the checkpoint the checkpoint API would have reached, and a lexer
        //- // error token still to be offered to it (then the checkpoint is InputNeeded)
        //- Checkpoint cp;
        //- Token errTok;
        //@end

        TyCursor(TyParseTables t, List<Token> tokens) {
            this.t = t;
            toks = tyEnded(tokens).toArray(new Token[0]);
        }

        Token next() {
            return t.check(toks[i++]);
        }

        /** The next token after an error. After the last one it is EOF. */
        Token nextOrEnd() {
            if (i < toks.length) {
                return next();
            }
            return t.check(toks[i - 1]);
        }
    }

    //@fx
    /** Whether the parser can shift a terminal after the reductions that it causes, on the first sp states. */
    static boolean tyShiftable(TyParseTables t, int[] states, int sp, int kind) {
        // The stack is the first sp of states, then n of more
        int[] more = new int[8];
        int n = 0;
        while (true) {
            int code = t.act(n > 0 ? more[n - 1] : states[sp - 1], kind);
            if (code == TyParseTables.NONE || code >= -1) {
                return code != TyParseTables.NONE;
            }
            int p = -code - 2, len = t.prodLen(p), above = Math.min(len, n);
            n -= above;
            sp -= len - above;
            int to = t.gotoOf(n > 0 ? more[n - 1] : states[sp - 1], t.prodLhs(p));
            if (n == more.length) {
                more = Arrays.copyOf(more, 2 * n);
            }
            more[n++] = to;
        }
    }

    //@end
    /**
     * The parsing loop without checkpoints: the stack is held in arrays and no intermediate states
     //@fx
     * are built. It returns the value on acceptance, else sets c.failed.
     //@plain
     //- * are built. It returns the value on acceptance, else sets c.cp (and c.errTok).
     //@end
     */
    static Object tyFast(TyParseTables t, int state, TyCursor c, int maxDepth, TyCx x) {
        int[] states = new int[256];
        int[] depths = new int[256]; // of the values
        Object[] values = new Object[256];
        Loc[] locs = new Loc[256];
        int sp = 1;
        states[0] = state;
        locs[0] = NO_LOC;
        TyActBase[] actBase = t.actBase;
        TyActCol[] actCols = t.actCols;
        TyActCode[] actCodes = t.actCodes;
        int prods = t.sh.prodLen.length;
        int reducing = t.reducing;
        // The next token, once it is read
        Token tok = null;
        //@fx
        // The terminal as which it is read (-1: that is not decided yet)
        int kind = -1;
        int[] steps = t.sh.steps;
        //@end
        while (true) {
            int p;
            if (state >= reducing) {
                p = t.actDefault[state];
            } else {
                if (tok == null) {
                    tok = c.next();
                    if (tok.kind() == 1) {
                        //@fx
                        c.failed = true;
                        //@plain
                        //- c.cp = new InputNeeded(tyEnvOf(t, states, values, locs, sp, null, depths, maxDepth, x));
                        //- c.errTok = tok;
                        //@end
                        return null;
                    }
                    //@fx
                    kind = -1;
                    //@end
                }
                //@fx
                // The production that every reading reduces by (-1: none)
                int early = -1;
                if (kind < 0) {
                    int at = t.readStep(state, tok.kind());
                    if (at > 0 && steps[at] == 0) {
                        early = steps[at + 1];
                    } else {
                        kind = tok.kind();
                        for (int i = at + 1, end = at > 0 ? at + steps[at] : 0; i <= end; i++) {
                            int k = steps[i] / 2;
                            if (steps[i] % 2 == 1 && !tyShiftable(t, states, sp, k)) {
                                continue;
                            }
                            try {
                                if (tyGuard(k, tok.value(), tok.loc(), x)) {
                                    kind = k;
                                    break;
                                }
                            } catch (TyActionFailure | ActionError e) {
                                c.failed = true;
                                return null;
                            }
                        }
                    }
                }
                int code;
                if (early >= 0) {
                    code = -early - 2;
                } else {
                    int ai = actBase[state] + kind;
                    if (actCols[ai] != kind) {
                        c.failed = true;
                        return null;
                    }
                    code = actCodes[ai];
                }
                //@plain
                //- int kind = tok.kind();
                //- int ai = actBase[state] + kind;
                //- if (actCols[ai] != kind) {
                //-     c.cp = tyDecide(tyEnvOf(t, states, values, locs, sp, tok, depths, maxDepth, x));
                //-     return null;
                //- }
                //- int code = actCodes[ai];
                //@end
                if (code >= 0) {
                    if (sp == states.length) {
                        int cap = sp * 2;
                        states = Arrays.copyOf(states, cap);
                        depths = Arrays.copyOf(depths, cap);
                        values = Arrays.copyOf(values, cap);
                        locs = Arrays.copyOf(locs, cap);
                    }
                    state = code;
                    states[sp] = state;
                    depths[sp] = 0;
                    values[sp] = tok.value();
                    locs[sp] = tok.loc();
                    sp++;
                    tok = null;
                    continue;
                }
                if (code == -1) {
                    return values[sp - 1];
                }
                p = -code - 2;
                if (p == prods) {
                    p = t.actDefault[state];
                }
            }
            int n = t.prodLen(p);
            int base = sp - n;
            Loc loc = n > 0 ? tyCovered(locs, base, sp) : new Loc(locs[base - 1].end(), locs[base - 1].end());
            Object value;
            int depth = tyDepth(t, p, depths, base);
            try {
                if (depth > maxDepth) {
                    throw tyNestedTooDeep(maxDepth, loc);
                }
                value = tyAction(p, values, locs, base, loc, x);
            } catch (TyActionFailure | ActionError e) {
                //@fx
                c.failed = true;
                //@plain
                //- SyntaxError info = e instanceof TyActionFailure f
                //-     ? tyError(f.loc, f.getMessage(), List.of(), "")
                //-     : tyError(loc, tyText(e.getMessage()), List.of(), "");
                //- Env env = tyEnvOf(t, states, values, locs, sp, tok, depths, maxDepth, x);
                //- c.cp = new HandlingError(env, Optional.of(info), info, n, p, false);
                //@end
                return null;
            }
            for (int k = base; k < sp; k++) {
                values[k] = null;
            }
            sp = base;
            if (sp == states.length) { // an empty production pushes without popping
                int cap = sp * 2;
                states = Arrays.copyOf(states, cap);
                depths = Arrays.copyOf(depths, cap);
                values = Arrays.copyOf(values, cap);
                locs = Arrays.copyOf(locs, cap);
            }
            state = t.gotoOf(states[base - 1], t.prodLhs(p));
            states[sp] = state;
            depths[sp] = depth;
            values[sp] = value;
            locs[sp] = loc;
            sp++;
        }
    }

    //@plain
    //- /** The persistent Env of a stack held in arrays. */
    //- static Env tyEnvOf(TyParseTables t, int[] states, Object[] values, Loc[] locs, int sp, Token la, int[] depths, int maxDepth, TyCx x) {
    //-     TyFrame top = null;
    //-     for (int k = 0; k < sp; k++) {
    //-         top = new TyFrame(states[k], values[k], locs[k], top, false, depths[k]);
    //-     }
    //-     return new Env(t, top, la, x, 0, 0, null, maxDepth);
    //- }
    //-
    //@end
    /** A symbol a repair inserts: a terminal (nt < 0) or a nonterminal with its value (in tok). */
    record TyInsert(int nt, Token tok) {}

    /** The errors, if there are as many as the caller wants, else null. */
    static List<SyntaxError> tyFull(Checkpoint cp, int max) {
        Env env;
        SyntaxError last = null;
        switch (cp) {
            case InputNeeded in -> env = in.env();
            case AboutToReduce r -> env = r.env();
            case Shifting s -> env = s.after();
            case HandlingError h -> {
                env = h.env;
                last = h.error.orElse(null);
            }
            default -> {
                return null;
            }
        }
        TyErrList errors = last != null ? new TyErrList(last, env.errors) : env.errors;
        return TyErrList.count(errors) < max ? null : tyFirst(TyErrList.list(errors), max);
    }

    /** At most max of the errors. */
    static List<SyntaxError> tyFirst(List<SyntaxError> errors, int max) {
        return errors.size() > max ? List.copyOf(errors.subList(0, max)) : errors;
    }

    //@fx
    /**
     * Parses, and goes on after errors, up to max of them (0: the default).
     *
     * In the fast loop there is one version of the states of the handlers, the current one. To go on after
     * an error takes those there were at every frame of the stack, so the parse starts again, with the loop
     * that keeps them. (Actions are pure.)
     */
    //@plain
    //- /** Parses, and goes on after errors, up to max of them (0: the default). */
    //@end
    static TyParsed tyRun(TyParseTables t, int state, List<Token> tokens, int max, int maxDepth, TyCx x) {
        maxDepth = maxDepth > 0 ? maxDepth : TY_MAX_DEPTH;
        TyCursor c = new TyCursor(t, tokens);
        //@fx
        Checkpoint cp = tyStart(t, state, x).withMaxDepth(maxDepth);
        Object v = tyFast(t, state, c, maxDepth, x);
        if (!c.failed) {
            return new TyParsed(v, true, List.of());
        }
        c.i = 0;
        //@plain
        //- Object v = tyFast(t, state, c, maxDepth, x);
        //- if (c.cp == null) {
        //-     return new TyParsed(v, true, List.of());
        //- }
        //- Checkpoint cp = c.errTok != null ? tyOffer(((InputNeeded) c.cp).env(), c.errTok) : c.cp;
        //@end
        return tyGoOn(t, cp, c, max > 0 ? max : TY_MAX_ERRORS);
    }

    /**
     * The rest of a parse, from the first error on.
     *
     * With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is
     * tried first. If neither helps, the parser still goes on to find more errors, but there is no value
     * then: it leaves out a token of a lexical error, does without the value of an action that failed, and
     * makes up tokens where one is missing. Actions run only where all their values are there.
     */
    static TyParsed tyGoOn(TyParseTables t, Checkpoint cp, TyCursor c, int max) {
        // Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
        ArrayDeque<TyInsert> pending = new ArrayDeque<>();
        ArrayList<Token> buf = new ArrayList<>();
        // The token after a repair is not repaired again: an action may fail there, and the parser would
        // find the same repair for ever. So this counts the tokens offered since the last repair.
        int since = 2;
        // The token being shifted is made up
        boolean isVoid = false;
        // There is no value at the end
        boolean lost = false;
        while (true) {
            List<SyntaxError> errors = tyFull(cp, max);
            if (errors != null) {
                return new TyParsed(null, false, errors);
            }
            switch (cp) {
                case InputNeeded in -> {
                    Env e = in.env();
                    if (!pending.isEmpty()) {
                        TyInsert ins = pending.removeFirst();
                        if (ins.nt() >= 0) {
                            // If an action failed since the repair, the stack may be another one, where the nonterminal has no place
                            int to = t.gotoOrNone(e.top.state, ins.nt());
                            if (to < 0) {
                                continue;
                            }
                            cp = tyDecide(e.push(to, ins.tok().value(), ins.tok().loc(), e.top, false));
                        } else {
                            isVoid = lost;
                            //@fx
                            cp = tyOfferPlain(e, ins.tok());
                            //@plain
                            //- cp = tyOffer(e, ins.tok());
                            //@end
                        }
                    } else {
                        since++;
                        cp = tyOffer(e, buf.isEmpty() ? c.nextOrEnd() : buf.remove(0));
                    }
                }
                case Shifting s -> {
                    if (isVoid) {
                        isVoid = false;
                        TyFrame f = s.after().top;
                        cp = tyDecide(s.after().push(f.state, null, f.loc, f.below, true));
                    } else {
                        cp = s.resume();
                    }
                }
                case AboutToReduce r -> cp = r.resume();
                case HandlingError h -> {
                    boolean may = !h.consume && since >= 2 && pending.isEmpty() && tyUnfit(h.env);
                    Env e = may && t.sh.repair ? tyTryRepair(h, true, pending, buf, c) : null;
                    if (e != null) {
                        since = 0;
                        cp = new InputNeeded(e);
                        continue;
                    }
                    e = tyLeave(h);
                    if (e != null) {
                        cp = tyDecide(e);
                        continue;
                    }
                    Shifting s = t.sh.recovers ? tyTryRecover(h, new TyErrList[1]) : null;
                    if (s != null) {
                        cp = s;
                        continue;
                    }
                    lost = true;
                    if (h.consume) {
                        cp = new InputNeeded(tyLeaveOut(h.env));
                        continue;
                    }
                    if (h.reduce >= 0) {
                        cp = tyDecide(tyReduceVoid(h));
                        continue;
                    }
                    e = may ? tyTryRepair(h, false, pending, buf, c) : null;
                    if (e != null) {
                        since = 0;
                        cp = new InputNeeded(e);
                        continue;
                    }
                    cp = tyRecover(h);
                }
                case Accepted a -> {
                    return new TyParsed(lost ? null : a.value(), !lost, tyFirst(a.errors(), max));
                }
                case Rejected r -> {
                    return new TyParsed(null, false, tyFirst(r.errors(), max));
                }
            }
        }
    }

    /** The parser without the lookahead. What follows from that is not reported for some tokens. */
    static Env tyLeaveOut(Env e) {
        return e.with(e.top, null, TY_ERR_SHIFTS, e.nest, e.errors);
    }

    // ---------------- Repairs ----------------
    //
    // The same search as every runtime: costs 1 to TY_REPAIR_COST, deletions from 0 up, insertions
    // depth-first (nonterminals with #[missing] first, then terminals). A repair fits if the parser takes
    // the next TY_REPAIR_CHECK tokens after it. Of those of the smallest cost, the one with which it gets
    // furthest in the next TY_REPAIR_TOKENS tokens is taken, or else the first. A repair whose value is kept
    // (#[repair]) inserts only what has no value or a #[missing] one. The search stops after
    // TY_REPAIR_BUDGET shifts and reductions, which are only simulated.

    static final int TY_REPAIR_COST = 3;
    static final int TY_REPAIR_CHECK = 3;
    static final int TY_REPAIR_TOKENS = 12;
    static final int TY_REPAIR_BUDGET = 4000;

    /**
     * Whether the error is a syntax error at the lookahead. Otherwise an action failed, which no edit of the
     * input repairs.
     */
    static boolean tyUnfit(Env env) {
        TyParseTables t = env.tables;
        //@fx
        return env.lookahead != null && env.top.state < t.reducing && env.read >= 0 && t.act(env.top.state, env.read) == TyParseTables.NONE;
        //@plain
        //- return env.lookahead != null && env.top.state < t.reducing && t.act(env.top.state, env.lookahead.kind()) == TyParseTables.NONE;
        //@end
    }

    /**
     * The stacks that a repair is tried on, of which a {@code T} is one end: one stack, or with #[glr] all
     * that are alive. Shifts and reductions on states only, as many as the budget allows.
     */
    abstract static class TyTrial<T> {
        final TyParseTables t;
        int budget;
        /** The stack after a step that shifted. */
        T top;

        TyTrial(TyParseTables t, int budget) {
            this.t = t;
            this.budget = budget;
        }

        /** Feeds a terminal: 0 after a shift (the stack is in top), 1 on accept, 2 on an error or without a budget. */
        abstract int step(T from, int kind);

        /** Pushes a nonterminal; the stack is in top. False if it has no place there. */
        abstract boolean push(T from, int nt);

        int mark() {
            return 0;
        }

        /** What was made since a mark is no longer used. */
        void undo(int mark) {}
    }

    static final class TyLrTrial extends TyTrial<TyFrame> {
        TyLrTrial(TyParseTables t, int budget) {
            super(t, budget);
        }

        @Override
        int step(TyFrame from, int kind) {
            while (true) {
                budget--;
                int code = t.act(from.state, kind);
                if (code == TyParseTables.NONE || budget < 0) {
                    return 2;
                }
                if (code == -1) {
                    return 1;
                }
                if (code >= 0) {
                    top = new TyFrame(code, null, from.loc, from);
                    return 0;
                }
                int p = -code - 2;
                TyFrame f = from;
                for (int i = t.prodLen(p); i > 0; i--) {
                    f = f.below;
                }
                from = new TyFrame(t.gotoOf(f.state, t.prodLhs(p)), null, f.loc, f);
            }
        }

        @Override
        boolean push(TyFrame from, int nt) {
            int to = t.gotoOrNone(from.state, nt);
            top = to < 0 ? null : new TyFrame(to, null, from.loc, from);
            return to >= 0;
        }
    }

    static final class TyRepairSearch<T> {
        final List<Token> toks;
        final TyTrial<T> trial;
        /** What a repair may insert: a terminal k as k, a nonterminal n as -n - 1. */
        final ArrayList<Integer> cands = new ArrayList<>();
        /** The best repair so far: the token that it gets to, how many are deleted, and the symbols inserted (null: none). */
        int best = -1;
        int deleted;
        List<Integer> inserted;

        /** {@code keep}: the value of the repair is kept. */
        TyRepairSearch(TyTrial<T> trial, boolean keep, List<Token> toks) {
            TyParseTables t = trial.t;
            this.toks = toks;
            this.trial = trial;
            if (keep) {
                for (int[] nt : t.sh.repairNts) {
                    cands.add(-nt[0] - 1);
                }
            }
            for (int k = 2; k < t.sh.repairTerms.length; k++) {
                int code = t.sh.repairTerms[k];
                if (code != -1 && !(keep && code == -3)) {
                    cands.add(k);
                }
            }
        }

        //@fx
        /** The token that the parser gets to from token i, if a token is taken in any reading. */
        int reach(T top, int i) {
            int n = toks.size(), far = i;
            if (i < n) {
                for (int k : trial.t.readings(toks.get(i).kind())) {
                    int st = trial.step(top, k);
                    if (st != 2) {
                        far = Math.max(far, st == 1 ? n : reach(trial.top, i + 1));
                    }
                    if (far == n) {
                        break;
                    }
                }
            }
            return far;
        }

        //@end
        /** Looks at a repair. True if none can be better. */
        boolean check(T top, int d, ArrayList<Integer> seq) {
            int n = toks.size();
            //@fx
            int i = reach(top, d);
            //@plain
            //- int i = d;
            //- while (i < n) {
            //-     int st = trial.step(top, toks.get(i).kind());
            //-     if (st == 2) {
            //-         break;
            //-     }
            //-     i = st == 1 ? n : i + 1;
            //-     top = trial.top;
            //- }
            //@end
            if (i >= Math.min(n, d + TY_REPAIR_CHECK) && i > best) {
                best = i;
                deleted = d;
                inserted = List.copyOf(seq);
            }
            return i == n;
        }

        boolean dfs(T top, int n, ArrayList<Integer> seq, int d) {
            int mark = trial.mark();
            if (n == 0) {
                boolean end = check(top, d, seq);
                trial.undo(mark);
                return end;
            }
            for (int c : cands) {
                if (trial.budget <= 0) {
                    return true;
                }
                boolean fits;
                if (c >= 0) {
                    fits = trial.step(top, c) == 0;
                } else {
                    trial.budget--;
                    fits = trial.push(top, -c - 1);
                }
                if (fits) {
                    seq.add(c);
                    if (dfs(trial.top, n - 1, seq, d)) {
                        return true;
                    }
                    seq.remove(seq.size() - 1);
                }
                trial.undo(mark);
            }
            return false;
        }

        /** Looks for the best repair of the smallest cost. */
        void run(T top) {
            for (int cost = 1; cost <= TY_REPAIR_COST && inserted == null; cost++) {
                for (int d = 0; d <= cost; d++) {
                    if (d > 0 && (d >= toks.size() || toks.get(d - 1).kind() == 0)) {
                        break;
                    }
                    if (dfs(top, cost - d, new ArrayList<>(), d)) {
                        return;
                    }
                }
            }
        }
    }

    /** Repairs the error of h if possible (the same as every runtime), else null. {@code keep}: the value is kept. */
    static Env tyTryRepair(HandlingError h, boolean keep, ArrayDeque<TyInsert> pending, ArrayList<Token> buf, TyCursor cur) {
        Env e = h.env;
        //@fx
        TyHost x = new TyHost(e.externs, e.states);
        //@plain
        //- Externs x = e.externs;
        //@end
        String how = tyApplyRepair(new TyLrTrial(e.tables, TY_REPAIR_BUDGET), e.top, keep, e.lookahead, pending, buf, cur, x);
        if (how == null) {
            return null;
        }
        Env c = e.unread(e.top);
        if (h.error.isPresent()) {
            c = c.withErrors(new TyErrList(tyRepaired(h.error.get(), keep, how), c.errors));
        }
        return c.withLookahead(null);
    }

    static SyntaxError tyRepaired(SyntaxError info, boolean keep, String how) {
        return keep ? tyError(info.loc(), tyMsg("{0} (repaired by {1})", tySaid(info), how), info.expected(), info.found()) : info;
    }

    /**
     * Looks for a repair before the token la. If there is one, pending gets what it inserts, buf what is
     * read after that, and the result says what it does. Else null.
     */
    static <T> String tyApplyRepair(TyTrial<T> stacks, T top, boolean keep, Token la, ArrayDeque<TyInsert> pending, ArrayList<Token> buf, TyCursor cur, TyCx externs) {
        TyParseTables t = stacks.t;
        ArrayList<Token> toks = new ArrayList<>();
        toks.add(la);
        while (toks.size() < TY_REPAIR_TOKENS && toks.get(toks.size() - 1).kind() != 0) {
            int k = toks.size() - 1;
            if (k == buf.size()) {
                buf.add(cur.nextOrEnd());
            }
            if (buf.get(k).kind() == 1) {
                break;
            }
            toks.add(buf.get(k));
        }
        TyRepairSearch<T> search = new TyRepairSearch<>(stacks, keep, toks);
        search.run(top);
        if (search.inserted == null) {
            return null;
        }
        int d = search.deleted;
        List<Integer> seq = search.inserted;
        Pos at = toks.get(d).loc().start();
        Loc loc = new Loc(at, at);
        ArrayList<TyInsert> inserted = new ArrayList<>();
        try {
            for (int c : seq) {
                if (c >= 0) {
                    int code = t.sh.repairTerms[c];
                    Object v = code >= 0 && keep ? tyAction(code, null, null, 0, loc, externs) : null;
                    inserted.add(new TyInsert(-1, new Token(c, v, loc, "")));
                } else {
                    for (int[] nt : t.sh.repairNts) {
                        if (nt[0] == -c - 1) {
                            Object v = tyAction(nt[1], null, null, 0, loc, externs);
                            inserted.add(new TyInsert(-c - 1, new Token(0, v, loc, "")));
                        }
                    }
                }
            }
        } catch (TyActionFailure | ActionError x) {
            return null;
        }
        ArrayList<String> names = new ArrayList<>(), deleted = new ArrayList<>();
        for (int c : seq) {
            names.add(tyText(c >= 0 ? t.sh.termNames[c] : t.sh.ntNames[-c - 1]));
        }
        for (Token tok : toks.subList(0, d)) {
            deleted.add(tyText(tok.kind() == 0 ? "end of input" : t.sh.termNames[tok.kind()]));
        }
        if (d > 0) {
            buf.subList(0, d - 1).clear();
        } else {
            buf.add(0, la);
        }
        pending.addAll(inserted);
        if (deleted.isEmpty()) {
            return tyMsg("inserting {0}", String.join(" ", names));
        }
        if (names.isEmpty()) {
            return tyMsg("deleting {0}", String.join(" ", deleted));
        }
        return tyMsg("replacing {0} with {1}", String.join(" ", deleted), String.join(" ", names));
    }

    // ---------------- GLR ----------------
    //
    // A graph-structured stack; reductions are recorded as derivations and evaluated after the parse,
    // once ambiguities are resolved. Every runtime runs the same algorithm.

    /**
     * The work of the parser is limited: it makes at most this many reductions for each token it has
     * read, and for TY_GLR_TOKENS more. (C++ takes about 10 per token.)
     */
    static final int TY_GLR_LIMIT = 200;
    static final int TY_GLR_TOKENS = 1000;

    static final class TyGNode {
        final int state;
        final Pos end;
        final int at; // the number of the token it was reached with
        final ArrayList<TyGEdge> edges = new ArrayList<>(2);
        TyGEdge up; // the last edge that leads here

        TyGNode(int state, Pos end, int at) {
            this.state = state;
            this.end = end;
            this.at = at;
        }
    }

    record TyGDeriv(int prod, TyGEdge[] kids, Pos end) {}

    static final class TyGEdge {
        final int num; // in the order they are made
        final TyGNode above;
        final TyGNode to;
        final TyGEdge up; // the edge made before this one that leads to the same node
        final Token leaf;
        final ArrayList<TyGDeriv> derivs;
        int score = -1; // number of #[prefer] productions in the best reading (-1: not computed yet)
        TyGDeriv best; // the first of the best readings, and how many there are
        int ties;
        boolean done;
        boolean isVoid; // no value: it has a token made up to find more errors, or its action failed
        Object value;
        Loc loc;
        int depth; // of the value

        TyGEdge(int num, TyGNode above, TyGNode to, Token leaf, TyGDeriv d) {
            this.num = num;
            this.above = above;
            this.to = to;
            this.up = to.up;
            to.up = this;
            above.edges.add(this);
            this.leaf = leaf;
            this.derivs = new ArrayList<>(1);
            if (d != null) {
                derivs.add(d);
            }
        }
    }

    static final int[] TY_NO_ACTIONS = new int[0];

    static int[] tyGlrActions(TyParseTables t, int state, int kind) {
        int code = t.act(state, kind);
        if (code == TyParseTables.NONE) {
            return TY_NO_ACTIONS;
        }
        int[] more = t.extra.get((long) state * t.nterms + kind);
        if (more == null) {
            return new int[] {code};
        }
        int[] out = new int[more.length + 1];
        out[0] = code;
        System.arraycopy(more, 0, out, 1, more.length);
        return out;
    }

    record TyGPath(TyGNode pred, TyGEdge[] kids) {}

    /**
     * Finds the paths for a reduction: with `via`, only those through that edge. All edges are
     * numbered below `bound`, so each path is found once, by its newest edge. `empty` has the edges
     * made at this token that lead to a node of this token (readings of nothing).
     */
    static final class TyGWalk {
        TyGEdge via;
        int bound;
        final ArrayList<TyGEdge> empty = new ArrayList<>();
        TyGEdge[] kids;
        final ArrayList<TyGPath> out = new ArrayList<>();
        /** The reductions so far, and how many there may be. */
        long work;
        long max;

        TyGWalk(long max) {
            this.max = max;
        }

        void paths(TyGItem it, int size) {
            via = it.via();
            bound = it.bound();
            kids = new TyGEdge[size];
            out.clear();
            if (via == null) {
                walk(it.n(), size);
            } else {
                find(it.n(), size);
            }
        }

        void walk(TyGNode node, int k) {
            if (k == 0) {
                work++;
                out.add(new TyGPath(node, kids.clone()));
                return;
            }
            for (TyGEdge e : node.edges) {
                if (e.num >= bound || work > max) {
                    break;
                }
                kids[k - 1] = e;
                walk(e.to, k - 1);
            }
        }

        /** Walks to `via`: only an edge made at this token leads to a node that it may start from. */
        void find(TyGNode node, int k) {
            if (k == 0) {
                return;
            }
            for (TyGEdge e : empty) {
                if (e.num >= via.num || work > max) {
                    break;
                }
                if (e.above == node) {
                    kids[k - 1] = e;
                    find(e.to, k - 1);
                }
            }
            if (via.above == node) {
                kids[k - 1] = via;
                walk(via.to, k - 1);
            }
        }
    }

    record TyGItem(TyGNode n, int p, TyGEdge via, int bound) {}

    /** The first node with a state, from index {@code from} on. */
    static TyGNode tyFindState(List<TyGNode> ns, int from, int state) {
        for (int i = from; i < ns.size(); i++) {
            if (ns.get(i).state == state) {
                return ns.get(i);
            }
        }
        return null;
    }

    /** Whether one of the nodes has an action from {@code least} on, up to {@code most}, for the terminal. */
    static boolean tyGlrHas(TyParseTables t, List<TyGNode> nodes, int kind, int least, int most) {
        for (TyGNode n : nodes) {
            for (int code : tyGlrActions(t, n.state, kind)) {
                if (code >= least && code <= most) {
                    return true;
                }
            }
        }
        return false;
    }

    /** Makes the edges. */
    static final class TyGraph {
        final TyParseTables t;
        int num; // of edges
        /** While something is only tried, the edges made for that. */
        ArrayList<TyGEdge> made;

        TyGraph(TyParseTables t) {
            this.t = t;
        }

        TyGEdge edge(TyGNode above, TyGNode to, Token leaf, TyGDeriv d) {
            TyGEdge e = new TyGEdge(num++, above, to, leaf, d);
            if (made != null) {
                made.add(e);
            }
            return e;
        }

        /** Forgets the edges tried since there were {@code mark} of them. */
        void undo(int mark) {
            for (int i = made.size() - 1; i >= mark; i--) {
                TyGEdge e = made.remove(i);
                e.to.up = e.up;
            }
        }

        /**
         * Makes every reduction that terminal {@code kind} allows on the stacks that end in the nodes
         * {@code live}: these and the nodes the reductions lead to, or null if there are too many.
         */
        ArrayList<TyGNode> reduce(TyGWalk w, List<TyGNode> live, int kind) {
            ArrayList<TyGNode> frontier = new ArrayList<>(live);
            int at = live.get(0).at;
            Pos end = live.get(0).end;
            w.empty.clear();
            int first = num; // the first edge of this token
            ArrayList<TyGItem> queue = new ArrayList<>();
            for (TyGNode n : live) {
                for (int code : tyGlrActions(t, n.state, kind)) {
                    if (code <= -2) {
                        queue.add(new TyGItem(n, -code - 2, null, num));
                    }
                }
            }
            for (int qi = 0; qi < queue.size(); qi++) {
                TyGItem it = queue.get(qi);
                int lhs = t.prodLhs(it.p());
                w.paths(it, t.prodLen(it.p()));
                if (w.work > w.max) {
                    return null;
                }
                for (TyGPath path : w.out) {
                    TyGNode pred = path.pred();
                    int s2 = t.gotoOf(pred.state, lhs);
                    TyGDeriv d = new TyGDeriv(it.p(), path.kids(), pred.end);
                    // Not one of live: if a repair inserted a nonterminal, that is a phrase of its own
                    TyGNode m = tyFindState(frontier, live.size(), s2);
                    if (m == null) {
                        m = new TyGNode(s2, end, at);
                        TyGEdge e = edge(m, pred, null, d);
                        if (pred.at == at) {
                            w.empty.add(e);
                        }
                        frontier.add(m);
                        for (int code : tyGlrActions(t, s2, kind)) {
                            if (code <= -2) {
                                queue.add(new TyGItem(m, -code - 2, null, num));
                            }
                        }
                        continue;
                    }
                    TyGEdge old = pred.up;
                    while (old != null && old.num >= first && old.above != m) {
                        old = old.up;
                    }
                    if (old != null && old.num >= first) {
                        // Another reading of the same symbol over the same input
                        old.derivs.add(d);
                        continue;
                    }
                    TyGEdge e = edge(m, pred, null, d);
                    // Paths through the new edge may allow reductions already done elsewhere: from its
                    // node, and from those that readings of nothing lead there from
                    for (TyGNode xn : frontier) {
                        if (xn != m && w.empty.isEmpty()) {
                            continue;
                        }
                        for (int code : tyGlrActions(t, xn.state, kind)) {
                            if (code <= -2 && t.prodLen(-code - 2) > 0) {
                                queue.add(new TyGItem(xn, -code - 2, e, num));
                            }
                        }
                    }
                    if (pred.at == at) {
                        w.empty.add(e);
                    }
                }
            }
            return frontier;
        }

        /** Pushes a symbol on the stacks that end in n: to its state in {@code next}, or into a new node there. */
        private void push(List<TyGNode> next, TyGNode n, int state, Token leaf, Pos end) {
            TyGNode m = tyFindState(next, 0, state);
            if (m == null) {
                m = new TyGNode(state, end, n.at + 1);
                next.add(m);
            }
            edge(m, n, leaf, null);
        }

        /** The nodes after a terminal: none if no stack takes it. */
        ArrayList<TyGNode> shift(List<TyGNode> frontier, int kind, Token leaf, Pos end) {
            ArrayList<TyGNode> next = new ArrayList<>();
            for (TyGNode n : frontier) {
                for (int code : tyGlrActions(t, n.state, kind)) {
                    if (code >= 0) {
                        push(next, n, code, leaf, end);
                    }
                }
            }
            return next;
        }

        /** The nodes after a nonterminal. */
        ArrayList<TyGNode> insert(List<TyGNode> frontier, int nt, Token leaf, Pos end) {
            ArrayList<TyGNode> next = new ArrayList<>();
            for (TyGNode n : frontier) {
                int to = t.gotoOrNone(n.state, nt);
                if (to >= 0) {
                    push(next, n, to, leaf, end);
                }
            }
            return next;
        }

        /**
         * Whether a stack that ends in one of the nodes {@code live} takes terminal {@code kind}; null if this
         * takes more reductions than w allows.
         */
        Boolean takes(TyGWalk w, List<TyGNode> live, int kind) {
            made = new ArrayList<>();
            ArrayList<TyGNode> all = reduce(w, live, kind);
            undo(0);
            made = null;
            return all == null ? null : (Boolean) tyGlrHas(t, all, kind, -1, Integer.MAX_VALUE);
        }
    }

    /** The stacks for a repair, in the graph itself: what is tried is taken back. */
    static final class TyGlrTrial extends TyTrial<List<TyGNode>> {
        final TyGraph g;

        TyGlrTrial(TyGraph g, int budget) {
            super(g.t, budget);
            this.g = g;
        }

        @Override
        int step(List<TyGNode> from, int kind) {
            budget--;
            if (budget < 0) {
                return 2;
            }
            TyGWalk w = new TyGWalk(budget);
            ArrayList<TyGNode> all = g.reduce(w, from, kind);
            budget -= (int) w.work;
            if (all == null) {
                return 2;
            }
            if (tyGlrHas(t, all, kind, -1, -1)) {
                return 1;
            }
            top = g.shift(all, kind, null, NO_LOC.end());
            return top.isEmpty() ? 2 : 0;
        }

        @Override
        boolean push(List<TyGNode> from, int nt) {
            top = g.insert(from, nt, null, NO_LOC.end());
            return !top.isEmpty();
        }

        @Override
        int mark() {
            return g.made.size();
        }

        @Override
        void undo(int mark) {
            g.undo(mark);
        }
    }

    /**
     * {@code live}: the nodes of the frontier before the reductions that the token caused. What they
     * take is expected. What was just read is that of the first stack that died.
     */
    static SyntaxError tyGlrSyntaxError(TyGraph g, List<TyGNode> frontier, List<TyGNode> live, Token tok) {
        TyParseTables t = g.t;
        int kind = tok.kind();
        ArrayList<TyGNode> dead = new ArrayList<>();
        for (TyGNode n : frontier) {
            if (tyGlrActions(t, n.state, kind).length == 0) {
                dead.add(n);
            }
        }
        if (dead.isEmpty()) {
            dead.addAll(frontier);
        }
        int r = t.error[dead.get(0).state];
        String found = kind == 0 ? "end of input" : t.sh.termNames[kind];
        ArrayList<Integer> kinds = new ArrayList<>();
        for (int k = 0; k < t.nterms; k++) {
            if (k != 1 && !Boolean.FALSE.equals(g.takes(new TyGWalk(TY_TRIAL_STEPS), live, k))) {
                kinds.add(k);
            }
        }
        ArrayList<Integer> at = new ArrayList<>(List.of(dead.get(0).state));
        for (TyGNode n : frontier) {
            at.add(n.state);
        }
        String desc = tyDescribe(t, at, kinds, kinds).desc();
        return tyError(tok.loc(), tyUnexpected(desc, t.sh.errCtx[r], tyText(found)), tyNames(t, kinds), found);
    }

    static Loc tyGlrSpan(TyGEdge e) {
        TyGEdge last = e;
        while (last.leaf == null && last.derivs.get(0).kids().length > 0) {
            TyGEdge[] kids = last.derivs.get(0).kids();
            last = kids[kids.length - 1];
        }
        Pos end = last.leaf != null ? last.leaf.loc().end() : last.derivs.get(0).end();
        // The first token that is not empty
        ArrayDeque<TyGEdge> todo = new ArrayDeque<>();
        todo.push(e);
        while (!todo.isEmpty()) {
            TyGEdge at = todo.pop();
            if (at.leaf == null) {
                TyGEdge[] kids = at.derivs.get(0).kids();
                for (int k = kids.length - 1; k >= 0; k--) {
                    todo.push(kids[k]);
                }
            } else if (!tyIsEmpty(at.leaf.loc())) {
                return new Loc(at.leaf.loc().start(), end);
            }
        }
        return new Loc(end, end);
    }

    /**
     * Finds the best readings of every edge below root, and scores it by them: the number of
     * #[prefer] productions they contain. The highest score is the best.
     */
    static void tyGlrScores(TyParseTables t, TyGEdge root) {
        ArrayDeque<Object[]> stack = new ArrayDeque<>();
        stack.push(new Object[] {root, false});
        while (!stack.isEmpty()) {
            Object[] it = stack.pop();
            TyGEdge e = (TyGEdge) it[0];
            if (e.score >= 0) {
                continue;
            }
            if (e.leaf != null) {
                e.score = 0;
                continue;
            }
            if (!(Boolean) it[1]) {
                stack.push(new Object[] {e, true});
                for (TyGDeriv d : e.derivs) {
                    for (TyGEdge k : d.kids()) {
                        if (k.score < 0) {
                            stack.push(new Object[] {k, false});
                        }
                    }
                }
                continue;
            }
            int score = -1;
            for (TyGDeriv d : e.derivs) {
                int s = t.sh.prefer[d.prod()] ? 1 : 0;
                for (TyGEdge k : d.kids()) {
                    s += k.score;
                }
                if (s > score) {
                    score = s;
                    e.best = d;
                    e.ties = 0;
                }
                if (s == score) {
                    e.ties++;
                }
            }
            e.score = score;
        }
    }

    /** Gets what the chosen readings are made of: tokens (true) and productions (false). */
    interface TySeen {
        void see(boolean token, int i, Loc loc);
    }

    /**
     * Runs the actions of the chosen readings, children first and left to right. What has no value because
     * of an error is void, and so is what it is a part of, whose action does not run. {@code errors} gets the
     * errors, up to {@code max}, {@code lost}: there is no value in any case. If only what the readings are
     * made of is asked for ({@code seen}), that an action fails is no error.
     */
    static TyParsed tyGlrEval(TyParseTables t, TyGEdge root, ArrayList<SyntaxError> errors, int max, int maxDepth, boolean lost, TyCx x, TySeen seen) {
        // After a syntax error, only the input as repaired may be ambiguous: the first reading does
        boolean first = !errors.isEmpty();
        tyGlrScores(t, root);
        ArrayDeque<TyGEdge> stack = new ArrayDeque<>();
        stack.push(root);
        while (!stack.isEmpty()) {
            TyGEdge e = stack.peek();
            if (e.done) {
                stack.pop();
                continue;
            }
            if (e.leaf != null) {
                e.value = e.leaf.value();
                e.loc = e.leaf.loc();
                e.done = true;
                stack.pop();
                if (seen != null) {
                    seen.see(true, e.leaf.kind(), e.loc);
                }
                continue;
            }
            TyGDeriv d = e.best;
            SyntaxError info = null;
            if (e.ties > 1 && !first) {
                e.loc = tyGlrSpan(e);
                String name = t.sh.ntNames[t.prodLhs(d.prod())];
                info = tyError(e.loc, tyMsg("ambiguous input: {0} ways to read this as {1}", String.valueOf(e.ties), tyText(name)), List.of(), "");
            } else {
                boolean pushed = false;
                for (int k = d.kids().length - 1; k >= 0; k--) {
                    if (!d.kids()[k].done) {
                        stack.push(d.kids()[k]);
                        pushed = true;
                    }
                }
                if (pushed) {
                    continue;
                }
                int n = d.kids().length;
                Object[] vals = new Object[n];
                Loc[] locs = new Loc[n];
                int[] depths = new int[n];
                for (int k = 0; k < n; k++) {
                    vals[k] = d.kids()[k].value;
                    locs[k] = d.kids()[k].loc;
                    depths[k] = d.kids()[k].depth;
                    e.isVoid |= d.kids()[k].isVoid;
                }
                e.loc = n > 0 ? tyCovered(locs, 0, n) : new Loc(d.end(), d.end());
                if (seen != null) {
                    seen.see(false, d.prod(), e.loc);
                }
                if (!e.isVoid) {
                    try {
                        e.depth = tyDepth(t, d.prod(), depths, 0);
                        if (e.depth > maxDepth) {
                            throw tyNestedTooDeep(maxDepth, e.loc);
                        }
                        e.value = tyAction(d.prod(), vals, locs, 0, e.loc, x);
                    } catch (TyActionFailure f) {
                        info = tyError(f.loc, f.getMessage(), List.of(), "");
                    } catch (ActionError f) {
                        info = tyError(e.loc, tyText(f.getMessage()), List.of(), "");
                    }
                    if (info != null && seen != null) {
                        e.isVoid = true;
                        e.depth = 0;
                        info = null;
                    }
                }
            }
            if (info != null) {
                e.isVoid = true;
                e.depth = 0;
                errors.add(info);
                if (errors.size() >= max) {
                    return new TyParsed(null, false, errors);
                }
            }
            e.done = true;
            stack.pop();
        }
        boolean none = lost || root.isVoid;
        return new TyParsed(none ? null : root.value, !none, errors);
    }

    /** The GLR parser between two tokens. */
    static final class TyGlr {
        final TyParseTables t;
        final TyGraph g;
        /**
         * The nodes that the stacks end in after each symbol that was pushed. Nothing changes them, so the
         * parser can go back to any of them.
         */
        final ArrayList<List<TyGNode>> history = new ArrayList<>();
        /** For places in it, what errorPlace found from there (null: not looked at). */
        final ArrayList<Integer> errorPlaces = new ArrayList<>();
        /** As in Env. */
        int errShifts;
        int nest;
        /** Repairs, as in tyGoOn. */
        final ArrayDeque<TyInsert> pending = new ArrayDeque<>();
        final ArrayList<Token> buf = new ArrayList<>();

        TyGlr(TyParseTables t, int state) {
            this.t = t;
            g = new TyGraph(t);
            history.add(List.of(new TyGNode(state, NO_LOC.end(), 0)));
        }

        List<TyGNode> live() {
            return history.get(history.size() - 1);
        }

        void back(int place) {
            history.subList(place + 1, history.size()).clear();
            if (errorPlaces.size() > place + 1) {
                errorPlaces.subList(place + 1, errorPlaces.size()).clear();
            }
        }

        /** 1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0. */
        int bracket(int place) {
            return Integer.signum(t.sh.errBracket[t.error[history.get(place).get(0).state]]);
        }

        /**
         * The last place where a stack takes the error symbol, and which is not within brackets that were closed
         * since, or -1. What is found is kept for the places that were looked at, so each is looked at once.
         */
        int errorPlace() {
            while (errorPlaces.size() < history.size()) {
                errorPlaces.add(null);
            }
            ArrayList<Integer> seen = new ArrayList<>();
            int found = -1;
            for (int i = history.size() - 1; i >= 0; i--) {
                if (errorPlaces.get(i) != null) {
                    found = errorPlaces.get(i);
                    break;
                }
                seen.add(i);
                if (Boolean.TRUE.equals(g.takes(new TyGWalk(TY_TRIAL_STEPS), history.get(i), 1))) {
                    found = i;
                    break;
                }
                // Past the brackets that end here
                int closed = Math.min(bracket(i), 0);
                while (closed < 0 && i > 0) {
                    closed += bracket(--i);
                }
            }
            for (int i : seen) {
                errorPlaces.set(i, found);
            }
            return found;
        }

        /** Whether a stack takes the error symbol at the place, and then terminal {@code kind}, as takes. */
        Boolean takesAfterError(TyGWalk w, int place, int kind) {
            w.work++;
            g.made = new ArrayList<>();
            ArrayList<TyGNode> all = g.reduce(w, history.get(place), 1);
            Boolean takes = null;
            if (all != null) {
                List<TyGNode> next = g.shift(all, 1, null, NO_LOC.end());
                if (next.isEmpty()) {
                    takes = false;
                } else {
                    all = g.reduce(w, next, kind);
                    if (all != null) {
                        takes = tyGlrHas(t, all, kind, -1, Integer.MAX_VALUE);
                    }
                }
            }
            g.undo(0);
            g.made = null;
            return takes;
        }

        /** A place to go on from, and whether the error symbol comes first there. */
        record TyPlace(int place, boolean isError) {}

        /** Where the parser goes on if the token ends what has the error, as tyLeave, or null. */
        TyPlace leavePlace(int kind) {
            boolean closes = t.sh.brackets[kind] == -1;
            if (!closes && !t.sh.recovers) {
                return null;
            }
            TyGWalk w = new TyGWalk(TY_TRIAL_STEPS);
            int closed = 0;
            boolean left = false;
            for (int i = history.size() - 1; i >= 0; i--) {
                if (closed == 0 && closes) {
                    Boolean takes = g.takes(w, history.get(i), kind);
                    if (takes == null) {
                        return null;
                    }
                    if (takes) {
                        return new TyPlace(i, false);
                    }
                }
                if (closed == 0 && (closes || left) && i + 1 < history.size()) {
                    Boolean takes = takesAfterError(w, i, kind);
                    if (takes == null) {
                        return null;
                    }
                    if (takes) {
                        return new TyPlace(i, true);
                    }
                }
                if (++w.work > w.max) {
                    return null;
                }
                closed += bracket(i);
                if (closed > 0) {
                    int r = t.error[history.get(i).get(0).state];
                    if (!t.sh.recovers || t.sh.errBracket[r] == kind || tyInCategory(t, t.sh.errInside[r], kind)) {
                        return null;
                    }
                    closed = 0;
                    left = true;
                }
            }
            return null;
        }

        /** Goes back to the place, and shifts the error symbol instead of what was read since and what is at {@code last}. */
        void shiftError(int place, Loc last, SyntaxError info) {
            Pos start = place + 1 < history.size() ? history.get(place + 1).get(0).edges.get(0).leaf.loc().start() : last.start();
            back(place);
            Token error = new Token(1, info, new Loc(start, last.end()), "");
            history.add(g.shift(g.reduce(new TyGWalk(Long.MAX_VALUE), live(), 1), 1, error, error.loc().end()));
        }

        /**
         * Goes back to the last place that takes the error symbol, and shifts it instead of what was read
         * since and, if it is discarded, the token. As tyTryRecover.
         */
        boolean recover(Token tok, SyntaxError info) {
            // Recovery just happened and this token still does not fit: discard it
            boolean again = tok.kind() != 1 && errShifts == TY_ERR_SHIFTS;
            if (again && tok.kind() == 0) {
                return false;
            }
            int place = errorPlace();
            if (place < 0) {
                return false;
            }
            nest = again ? Math.max(nest + t.sh.brackets[tok.kind()], 0) : 0;
            shiftError(place, tok.loc(), info);
            errShifts = TY_ERR_SHIFTS;
            if (!again && tok.kind() != 1) {
                buf.add(0, tok);
            }
            return true;
        }

        String repair(boolean keep, Token tok, TyCursor cur, TyCx x) {
            g.made = new ArrayList<>();
            String how = tyApplyRepair(new TyGlrTrial(g, TY_REPAIR_BUDGET), live(), keep, tok, pending, buf, cur, x);
            g.undo(0);
            g.made = null;
            return how;
        }
    }

    /**
     * Parses with the GLR parser, and goes on after errors as tyGoOn, up to {@code max} of them.
     * {@code limit}: reductions per token. (0: the default for both.)
     */
    static TyParsed tyGlrRun(TyParseTables t, int state, List<Token> tokens, int max, int limit, int maxDepth, TyCx x) {
        return tyGlrParse(t, state, tokens, max, limit, maxDepth, x, null);
    }

    /** {@code seen}: see tyGlrEval. */
    static TyParsed tyGlrParse(TyParseTables t, int state, List<Token> tokens, int max, int limit, int maxDepth, TyCx x, TySeen seen) {
        max = max > 0 ? max : TY_MAX_ERRORS;
        limit = limit > 0 ? limit : TY_GLR_LIMIT;
        maxDepth = maxDepth > 0 ? maxDepth : TY_MAX_DEPTH;
        TyCursor cur = new TyCursor(t, tokens);
        TyGlr p = new TyGlr(t, state);
        TyGraph g = p.g;
        ArrayList<SyntaxError> errors = new ArrayList<>();
        TyGWalk w = new TyGWalk(0);
        long count = TY_GLR_TOKENS;
        // There is no value at the end
        boolean lost = false;
        while (true) {
            boolean made = false;
            Token tok;
            if (!p.pending.isEmpty()) {
                TyInsert ins = p.pending.poll();
                tok = ins.tok();
                if (ins.nt() >= 0) {
                    p.history.add(g.insert(p.live(), ins.nt(), tok, tok.loc().end()));
                    continue;
                }
                made = lost;
            } else {
                tok = p.buf.isEmpty() ? cur.nextOrEnd() : p.buf.remove(0);
            }
            int kind = tok.kind();
            if (kind == 1) {
                // An error token from the lexer has already been diagnosed
                SyntaxError info = tyTokenError(tok);
                errors.add(info);
                if (errors.size() >= max) {
                    return new TyParsed(null, false, errors);
                }
                if (!t.sh.recovers || !p.recover(tok, info)) {
                    // Leave it out
                    lost = true;
                    p.errShifts = TY_ERR_SHIFTS;
                }
                continue;
            }
            w.max = limit * ++count;
            ArrayList<TyGNode> frontier = g.reduce(w, p.live(), kind);
            if (frontier == null) {
                errors.add(tyError(tok.loc(), tyMsg("too ambiguous: gave up after {0} reductions", String.valueOf(w.max)), List.of(), ""));
                return new TyParsed(null, false, errors);
            }
            if (kind == 0) {
                for (TyGNode n : frontier) {
                    if (tyGlrHas(t, List.of(n), 0, -1, -1)) {
                        return tyGlrEval(t, n.edges.get(0), errors, max, maxDepth, lost, x, seen);
                    }
                }
            }
            ArrayList<TyGNode> next = g.shift(frontier, kind, tok, tok.loc().end());
            if (!next.isEmpty()) {
                if (made) {
                    for (TyGNode n : next) {
                        for (TyGEdge e : n.edges) {
                            e.isVoid = true;
                        }
                    }
                }
                p.history.add(next);
                p.errShifts = Math.max(p.errShifts, 1) - 1;
                continue;
            }
            // No stack takes the token. As in tyGoOn, right after an error this is not reported
            SyntaxError error = p.errShifts == 0 ? tyGlrSyntaxError(g, frontier, p.live(), tok) : null;
            if (error != null && errors.size() + 1 >= max) {
                errors.add(error);
                return new TyParsed(null, false, errors);
            }
            if (t.sh.repair) {
                String how = p.repair(true, tok, cur, x);
                if (how != null) {
                    if (error != null) {
                        errors.add(tyRepaired(error, true, how));
                    }
                    continue;
                }
            }
            if (error != null) {
                errors.add(error);
            }
            if (p.errShifts == TY_ERR_SHIFTS && p.nest == 0) {
                TyGlr.TyPlace to = p.leavePlace(kind);
                if (to != null) {
                    if (to.isError()) {
                        // What was dropped ends where the last symbol ends
                        Pos end = p.live().get(0).end;
                        p.shiftError(to.place(), new Loc(end, end), errors.get(errors.size() - 1));
                    } else {
                        p.back(to.place());
                    }
                    p.buf.add(0, tok);
                    continue;
                }
            }
            if (t.sh.recovers && p.recover(tok, errors.get(errors.size() - 1))) {
                continue;
            }
            lost = true;
            if (p.repair(false, tok, cur, x) == null) {
                return new TyParsed(null, false, errors);
            }
        }
    }

    // #if dialects
    // ---------------- Other dialects ----------------
    //
    // After a syntax error the text is read with the tables of the other configurations of the features,
    // the nearest first, until one takes all of it. What that one uses and the chosen one does not have is why
    // the text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
    // tokens. Every runtime does the same.

    /** Conditions are numbers, 0 for what is in every dialect. */
    static final class TyDialects {
        // The tables of a configuration
        final java.util.function.IntFunction<TyParseTables> table;
        final java.util.function.IntFunction<TyLexTables> lexer;
        // What needs a condition ("": nothing to call it), and its text ("": something else is to blame)
        final String[] what;
        final String[] text;
        // holds[when * configs + config]: 1 if it holds
        final int[] holds;
        final int configs;
        // The condition of each production, and where it is in the grammar with those of its symbols
        final int[] prods;
        final int[] live;
        final int[] terms;
        // The conditions of the states of the lexer that accept a skip with one
        final HashMap<Integer, Integer> skips = new HashMap<>();
        // The configurations to try for each: as many for all
        final int[] tries;

        TyDialects(java.util.function.IntFunction<TyParseTables> table, java.util.function.IntFunction<TyLexTables> lexer, TyReader r) {
            this.table = table;
            this.lexer = lexer;
            what = r.strs();
            text = r.strs();
            holds = r.ints();
            configs = holds.length / what.length;
            prods = r.ints();
            live = r.ints();
            terms = r.ints();
            int[] pairs = r.ints();
            for (int i = 0; i < pairs.length; i += 2) {
                skips.put(pairs[i], pairs[i + 1]);
            }
            tries = r.ints();
        }

        boolean has(int when, int config) {
            return when == 0 || holds[when * configs + config] != 0;
        }

        /** Whether the condition a is enough for b. */
        boolean implies(int a, int b) {
            for (int k = 0; k < configs; k++) {
                if (has(a, k) && !has(b, k)) {
                    return false;
                }
            }
            return true;
        }

        /**
         * Adds a place that needs a condition, unless the chosen dialect has it. If something else that begins there
         * needs one too, only the stronger one counts, by the better name.
         */
        void note(int chosen, ArrayList<TyNote> notes, Loc at, int w) {
            if (has(w, chosen)) {
                return;
            }
            for (int i = 0; i < notes.size(); i++) {
                TyNote n = notes.get(i);
                if (n.loc().start().offset() != at.start().offset()) {
                    continue;
                }
                boolean enough = implies(n.when(), w), needed = implies(w, n.when());
                if (needed && (!enough || !what[w].isEmpty())) {
                    notes.set(i, new TyNote(n.loc(), w));
                }
                if (enough || needed) {
                    return;
                }
            }
            notes.add(new TyNote(at, w));
        }
    }

    /** A place that needs a condition, by its number. */
    record TyNote(Loc loc, int when) {}

    /**
     * A piece of the text that a lexer skips, from start to end: one match, or all until the lexical context that it
     * enters is left. notes: the skips in it that the chosen dialect does not have.
     */
    record TySkip(int start, int end, List<TyNote> notes) {}

    /** What the lexer skips in the text. */
    static ArrayList<TySkip> tySkips(TyDialects d, int chosen, TyLexTables l, String text) {
        ArrayList<TySkip> out = new ArrayList<>();
        byte[] data = tyUtf8(text);
        TyFar far = new TyFar(l, data);
        Pos pos = START_POS;
        // The piece that is being read: where it starts (-1: there is none), and what is in it
        int piece = -1;
        List<TyNote> notes = List.of();
        //@if contexts
        // The lexical contexts that were entered; how many there are around the piece, and around the last noted
        // skip while its context lasts (-1: there is none)
        ArrayList<Integer> stack = new ArrayList<>();
        int around = 0, noted = -1;
        //@end
        for (int start = 0; start < data.length;) {
            //@if contexts
            int state = stack.isEmpty() ? l.start : l.starts[stack.get(stack.size() - 1)];
            far.match(state, start);
            //@else
            //@- int state = l.start;
            //@- far.match(start);
            //@end
            int last = start + Math.max(far.len, 1), kind = far.acc;
            for (int i = start; kind != 0 && i < last; i++) {
                state = l.trans[state * l.numClasses + l.byteClass[data[i] & 0xFF]];
            }
            Pos end = tyAdvance(data, pos, start, last);
            //@if contexts
            int depth = stack.size();
            if (kind >= l.specialFrom) {
                int[] special = l.special[kind - l.specialFrom];
                kind = special[0];
                if (special[2] > 1) {
                    stack.add(special[2] - 2);
                } else if (special[2] == 1 && depth > 0) {
                    stack.remove(depth - 1);
                }
            }
            //@end
            //@if kept
            boolean skip = kind == 1 || kind >= l.kinds;
            //@else
            //@- boolean skip = kind == 1;
            //@end
            if (skip) {
                if (piece < 0) {
                    piece = pos.offset();
                    notes = new ArrayList<>();
                    //@if contexts
                    around = depth;
                    //@end
                }
                int w = d.skips.getOrDefault(state, 0);
                //@if contexts
                w = noted < 0 ? w : 0;
                //@end
                if (!d.has(w, chosen)) {
                    notes.add(new TyNote(new Loc(pos, end), w));
                    //@if contexts
                    noted = depth;
                    //@end
                }
                //@if contexts
                noted = stack.size() <= noted ? -1 : noted;
                if (stack.size() <= around) {
                    out.add(new TySkip(piece, end.offset(), notes));
                    piece = -1;
                }
                //@else
                //@- out.add(new TySkip(piece, end.offset(), notes));
                //@- piece = -1;
                //@end
            } else {
                piece = -1;
                //@if contexts
                noted = -1;
                //@end
            }
            start = last;
            pos = end;
        }
        return out;
    }

    /** Adds the skips of the text as another dialect that the chosen one does not have, unless it skips the same text. */
    static void tyNoteSkips(TyDialects d, int chosen, int other, String text, ArrayList<TyNote> out) {
        if (d.skips.isEmpty() || d.lexer.apply(chosen) == d.lexer.apply(other)) {
            return;
        }
        ArrayList<TySkip> theirs = tySkips(d, chosen, d.lexer.apply(other), text);
        theirs.removeIf(p -> p.notes().isEmpty());
        if (theirs.isEmpty()) {
            return;
        }
        ArrayList<TySkip> mine = tySkips(d, chosen, d.lexer.apply(chosen), text);
        // What the chosen dialect skips without a token between
        int start = 0, end = 0, k = 0;
        for (TySkip p : theirs) {
            for (; end < p.end() && k < mine.size(); k++) {
                TySkip q = mine.get(k);
                start = q.start() == end ? start : q.start();
                end = q.end();
            }
            if (start > p.start() || end < p.end()) {
                out.addAll(p.notes());
            }
        }
    }

    static List<Token> tyRelex(TyLexTables l, String text, Externs x) {
        //@if kept
        return tyLex(l, text, x, null);
        //@else
        //@- return tyLex(l, text, x);
        //@end
    }

    // #end
    // #if lr-dialects
    /**
     * A symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the tokens from
     * first to end that it stands for; and how many phrases were found up to its end.
     */
    record TySpan(int sym, int first, int end, int upto) {}

    /** A phrase of a production that the chosen dialect does not have. from: the first phrase in it. */
    record TyPhrase(int prod, TySpan span, TySpan[] parts, int from) {}

    /** A phrase that the chosen dialect does not have, with the token where it fails (-1: its condition says nothing). */
    record TyFound(int phrase, int at) {}

    /** A token as the terminal that it is read as. */
    record TyToken(int kind, Loc loc) {}

    /** The text read as another dialect, against the tables of the chosen one. */
    static final class TyReading {
        final TyDialects d;
        final int chosen;
        final TyParseTables t;
        final ArrayList<TyToken> tokens = new ArrayList<>();
        /** Inner ones and those further left first. */
        final ArrayList<TyPhrase> phrases = new ArrayList<>();
        /** The symbols on the stack of the other dialect. */
        final ArrayList<TySpan> symbols = new ArrayList<>();
        /** Stacks of states: each state with the index of the one below it, the bottom with its own. */
        int[] stacks = new int[64];
        int size;
        /**
         * For each nonterminal, once it is known, a state that can go on after it and the one that this leads to
         * (empty: none). What a phrase can be does not depend on the state.
         */
        final HashMap<Integer, int[]> starts = new HashMap<>();
        /** How many parts were read, at most MAX_READS: that, and that each phrase is explained once, limits the work. */
        int reads;
        static final int MAX_READS = 1000;

        TyReading(TyDialects d, int chosen) {
            this.d = d;
            this.chosen = chosen;
            this.t = d.table.apply(chosen);
        }

        /** The other dialect reads the last token, as this terminal. */
        void shift(int kind) {
            symbols.add(new TySpan(kind, tokens.size() - 1, tokens.size(), phrases.size()));
        }

        /** The other dialect reads the last n symbols as the nonterminal, before the token at. */
        void reduce(int prod, int lhs, int n, int at) {
            List<TySpan> last = symbols.subList(symbols.size() - n, symbols.size());
            TySpan[] parts = last.toArray(new TySpan[0]);
            last.clear();
            boolean unknown = !d.has(d.live[prod], chosen);
            TySpan span = new TySpan(-lhs - 1, n > 0 ? parts[0].first() : at, at, phrases.size() + (unknown ? 1 : 0));
            if (unknown) {
                phrases.add(new TyPhrase(prod, span, parts, symbols.isEmpty() ? 0 : symbols.get(symbols.size() - 1).upto()));
            }
            symbols.add(span);
        }

        /** What the chosen dialect does not have, at most TY_MAX_ERRORS. */
        ArrayList<TyNote> notes(int state) {
            ArrayList<TyNote> notes = new ArrayList<>();
            ArrayDeque<TyFound> todo = new ArrayDeque<>(read(state, -1, new TySpan(0, 0, tokens.size() - 1, phrases.size()), 0));
            // Of each phrase: 1 once it was explained, 2 with a token
            int[] explained = new int[phrases.size()];
            while (!todo.isEmpty() && notes.size() < TY_MAX_ERRORS) {
                TyFound f = todo.pop();
                // (One that contains it may have it too)
                int how = f.at() < 0 ? 1 : 2;
                if (explained[f.phrase()] >= how) {
                    continue;
                }
                explained[f.phrase()] = how;
                TyPhrase p = phrases.get(f.phrase());
                TySpan span = p.span();
                int at = f.at();
                if (at >= 0) {
                    d.note(chosen, notes, span.first() <= at && at < span.end() ? tokens.get(at).loc() : loc(span), d.prods[p.prod()]);
                }
                ArrayList<TyFound> inner = new ArrayList<>();
                int from = p.from();
                for (TySpan part : p.parts()) {
                    if (part.sym() >= 0) {
                        d.note(chosen, notes, loc(part), d.terms[part.sym()]);
                    } else {
                        int[] start = start(-part.sym() - 1);
                        if (start.length > 0) {
                            inner.addAll(read(start[0], start[1], part, from));
                        } else {
                            // The chosen dialect does not have the nonterminal at all. So its productions are not what
                            // is missing, but for the one with the token
                            inner.add(new TyFound(part.upto() - 1, part.first() <= at && at < part.end() ? at : -1));
                        }
                    }
                    from = part.upto();
                }
                for (int i = inner.size() - 1; i >= 0; i--) {
                    todo.push(inner.get(i));
                }
            }
            return notes;
        }

        int[] start(int nt) {
            return starts.computeIfAbsent(nt, n -> {
                for (int s = 0; s < t.gotoBase.length; s++) {
                    int to = t.gotoOrNone(s, n);
                    if (to >= 0) {
                        return new int[] {s, to};
                    }
                }
                return new int[0];
            });
        }

        Loc loc(TySpan s) {
            Pos start = tokens.get(s.first()).loc().start();
            return new Loc(start, s.end() > s.first() ? tokens.get(s.end() - 1).loc().end() : start);
        }

        /**
         * Reads the tokens of the span as the chosen dialect does, from the state, up to goal (-1: the whole text).
         * Where that fails, a phrase of the other dialect is why, which counts as read then. Gives these, each with
         * the token. from: the first phrase in the span.
         */
        ArrayList<TyFound> read(int state, int goal, TySpan span, int from) {
            ArrayList<TyFound> found = new ArrayList<>();
            if (++reads > MAX_READS) {
                return found;
            }
            size = 0;
            push(state, 0);
            // The stack before each token
            int[] before = new int[span.end() - span.first() + 1];
            int i = span.first();
            while (found.size() < TY_MAX_ERRORS) {
                int top = before[i - span.first()], kind = tokens.get(i).kind();
                if (i < span.end()) {
                    int after = take(top, kind, kind);
                    if (after >= 0) {
                        i++;
                        before[i - span.first()] = after;
                        continue;
                    }
                } else if (goal < 0 ? take(top, 0, 0) >= 0 : ends(top, goal, kind)) {
                    break;
                }
                // The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token
                // that it does not have must be in the phrase
                boolean unknown = i < span.end() && !d.has(d.terms[kind], chosen);
                int after = -1, k = from;
                for (; k < span.upto(); k++) {
                    TySpan p = phrases.get(k).span();
                    if (p.first() > i || p.end() < i || p.end() == i && unknown) {
                        continue;
                    }
                    after = take(before[p.first() - span.first()], p.sym(), tokens.get(p.first()).kind());
                    if (after >= 0) {
                        break;
                    }
                }
                if (after < 0) {
                    // Only precedences differ
                    break;
                }
                found.add(new TyFound(k, i));
                from = k + 1;
                i = phrases.get(k).span().end();
                before[i - span.first()] = after;
            }
            return found;
        }

        int push(int state, int below) {
            if (2 * size == stacks.length) {
                stacks = Arrays.copyOf(stacks, 4 * size);
            }
            stacks[2 * size] = state;
            stacks[2 * size + 1] = below;
            return size++;
        }

        /**
         * The stack after the symbol, or -1 if it does not fit. next: the terminal that causes the reductions before a
         * nonterminal.
         */
        int take(int top, int sym, int next) {
            for (int steps = 0; steps < TY_TRIAL_STEPS && top >= 0; steps++) {
                int state = stacks[2 * top], code = t.act(state, next);
                if (sym < 0) {
                    int to = t.gotoOrNone(state, -sym - 1);
                    if (to >= 0) {
                        return push(to, top);
                    }
                } else if (code == TyParseTables.NONE) {
                    return -1;
                } else if (code == -1) {
                    return top;
                } else if (code >= 0) {
                    return push(code, top);
                }
                top = reduced(top, code);
            }
            return -1;
        }

        /** Whether what is on the stack is a phrase that leads to the state goal. */
        boolean ends(int top, int goal, int next) {
            for (int steps = 0; steps < TY_TRIAL_STEPS && top >= 0; steps++) {
                int state = stacks[2 * top];
                if (state == goal && stacks[2 * top + 1] == 0 && top != 0) {
                    return true;
                }
                top = reduced(top, t.act(state, next));
            }
            return false;
        }

        /**
         * The stack after a reduction: by the code, if it is one, else by the production that the state reduces by most
         * often (what follows a phrase may not be possible where it is read here). -1 if there is none, or not on this
         * stack.
         */
        int reduced(int top, int code) {
            int state = stacks[2 * top], prod = -1;
            if (code <= -2 && code != TyParseTables.NONE) {
                prod = -code - 2;
            } else {
                for (int k = 0; k < t.nterms && prod < 0; k++) {
                    int c = t.act(state, k);
                    if (c <= -2 && c != TyParseTables.NONE) {
                        prod = t.actDefault[state];
                    }
                }
                if (prod < 0) {
                    return -1;
                }
            }
            for (int i = t.prodLen(prod); i > 0; i--) {
                if (top == 0) {
                    return -1;
                }
                top = stacks[2 * top + 1];
            }
            int to = t.gotoOrNone(stacks[2 * top], t.prodLhs(prod));
            return to < 0 ? -1 : push(to, top);
        }
    }

    //@fx
    /**
     * Reads the text as the dialect other from the start state, and notes what the chosen one does not have.
     * Null if it is an error there too. The actions run, since what a token is may depend on their effects, and an error
     * of one is an error.
     */
    static ArrayList<TyNote> tyTry(TyDialects d, int chosen, int other, int state, String text, int[] limits, java.util.function.Supplier<TyHost> host) {
        TyParseTables t = d.table.apply(other);
        TyLexTables l = d.lexer.apply(other);
        TyReading r = new TyReading(d, chosen);
        TyHost x = host.get();
        List<Token> tokens = tyRelex(l, text, x.x);
        Checkpoint cp = tyStart(t, state, x).withMaxDepth(limits[1]);
        while (true) {
            if (cp instanceof InputNeeded c) {
                Token tok = tokens.get(r.tokens.size());
                if (tok.kind() == 1) {
                    return null;
                }
                r.tokens.add(new TyToken(tok.kind(), tok.loc()));
                cp = tyOffer(c.env(), tok);
            } else if (cp instanceof Shifting c) {
                int kind = c.before().read, last = r.tokens.size() - 1;
                r.tokens.set(last, new TyToken(kind, r.tokens.get(last).loc()));
                r.shift(kind);
                cp = c.resume();
            } else if (cp instanceof AboutToReduce c) {
                int prod = c.production();
                r.reduce(prod, t.prodLhs(prod), t.prodLen(prod), r.tokens.size() - (c.env().lookahead == null ? 0 : 1));
                cp = c.resume();
            } else if (cp instanceof Accepted) {
                ArrayList<TyNote> notes = r.notes(state);
                tyNoteSkips(d, chosen, other, text, notes);
                return notes;
            } else {
                return null;
            }
        }
    }

    //@plain
    //- /**
    //-  * Reads the text as the dialect other from the start state, and notes what the chosen one does not have.
    //-  * Null if it is an error there too.
    //-  */
    //- static ArrayList<TyNote> tyTry(TyDialects d, int chosen, int other, int state, String text, int[] limits, Externs x) {
    //-     TyParseTables t = d.table.apply(other);
    //-     TyLexTables l = d.lexer.apply(other);
    //-     TyReading r = new TyReading(d, chosen);
    //-     int[] stack = new int[64];
    //-     int top = 0;
    //-     stack[0] = state;
    //-     for (Token tok : tyRelex(l, text, x)) {
    //-         int kind = tok.kind(), at = r.tokens.size();
    //-         if (kind == 1) {
    //-             return null;
    //-         }
    //-         r.tokens.add(new TyToken(kind, tok.loc()));
    //-         while (true) {
    //-             int code = t.act(stack[top], kind);
    //-             if (code == TyParseTables.NONE) {
    //-                 return null;
    //-             }
    //-             if (code == -1) {
    //-                 ArrayList<TyNote> notes = r.notes(state);
    //-                 tyNoteSkips(d, chosen, other, text, notes);
    //-                 return notes;
    //-             }
    //-             int to = code;
    //-             if (code >= 0) {
    //-                 r.shift(kind);
    //-             } else {
    //-                 int prod = -code - 2;
    //-                 r.reduce(prod, t.prodLhs(prod), t.prodLen(prod), at);
    //-                 top -= t.prodLen(prod);
    //-                 to = t.gotoOf(stack[top], t.prodLhs(prod));
    //-             }
    //-             if (++top == stack.length) {
    //-                 stack = Arrays.copyOf(stack, 2 * top);
    //-             }
    //-             stack[top] = to;
    //-             if (code >= 0) {
    //-                 break;
    //-             }
    //-         }
    //-     }
    //-     return null;
    //- }
    //-
    //@end
    // #end
    // #if glr-dialects
    /**
     * Reads the text as the dialect other from the start state, and notes what the chosen one does not have.
     * Null if it is an error there too. The actions do run: which reading is the best is known only then.
     */
    static ArrayList<TyNote> tyTry(TyDialects d, int chosen, int other, int state, String text, int[] limits, Externs x) {
        ArrayList<TyNote> notes = new ArrayList<>();
        TySeen seen = (token, i, loc) -> {
            if (notes.size() < TY_MAX_ERRORS) {
                d.note(chosen, notes, loc, token ? d.terms[i] : d.prods[i]);
            }
        };
        if (!tyGlrParse(d.table.apply(other), state, tyRelex(d.lexer.apply(other), text, x), 1, limits[0], limits[1], x, seen).errors().isEmpty()) {
            return null;
        }
        tyNoteSkips(d, chosen, other, text, notes);
        return notes;
    }

    // #end
    // #if dialects
    /**
     * Parses the text as the chosen dialect, by {@code parse}. If it is of another one, the errors say so, or with
     * a level it is parsed as that, and {@code first} gets the reports of that level. {@code limits}: of a GLR parser, and
     * of the depth.
     */
    //@fx
    static TyParsed tyRunDialects(java.util.function.IntFunction<TyParsed> parse, TyDialects d, int chosen, int state, String text, int max, int[] limits, java.util.function.Supplier<TyHost> x, Level lenient, List<Report> first) {
    //@plain
    //- static TyParsed tyRunDialects(java.util.function.IntFunction<TyParsed> parse, TyDialects d, int chosen, int state, String text, int max, int[] limits, Externs x, Level lenient, List<Report> first) {
    //@end
        TyParsed r = parse.apply(chosen);
        // (An error that an action made has no `found`)
        List<SyntaxError> made = r.errors().stream().filter(e -> e.found().isEmpty()).toList();
        if (made.size() == r.errors().size()) {
            return r;
        }
        java.util.Comparator<SyntaxError> order = java.util.Comparator.comparingInt(e -> e.loc().start().offset());
        int n = d.tries.length / d.configs;
        // The first that takes the text with reasons, else the first (only precedences may differ)
        int taken = -1;
        List<TyNote> reasons = List.of();
        for (int k = chosen * n; k < chosen * n + n && reasons.isEmpty(); k++) {
            ArrayList<TyNote> notes = tyTry(d, chosen, d.tries[k], state, text, limits, x);
            if (notes != null && (taken < 0 || !notes.isEmpty())) {
                taken = d.tries[k];
                notes.sort(java.util.Comparator.comparingInt(e -> e.loc().start().offset()));
                reasons = notes.subList(0, Math.min(notes.size(), TY_MAX_ERRORS));
            }
        }
        if (taken < 0 || reasons.isEmpty() && lenient == Level.DEFAULT) {
            return r;
        }
        ArrayList<SyntaxError> why = new ArrayList<>();
        for (TyNote note : reasons) {
            String what = d.what[note.when()], when = tyText(d.text[note.when()]);
            String message = what.isEmpty() ? tyMsg("requires {0}", when) : tyMsg("{0} requires {1}", tyText(what), when);
            why.add(tyError(note.loc(), message, List.of(), ""));
        }
        if (lenient == Level.DEFAULT) {
            why.addAll(made);
            why.sort(order);
            return new TyParsed(r.value(), r.ok(), tyFirst(why, max > 0 ? max : TY_MAX_ERRORS));
        }
        if (lenient != Level.NONE) {
            TyReporter out = new TyReporter(null);
            // (If it is not known why, the errors tell where)
            for (SyntaxError e : reasons.isEmpty() ? r.errors() : why) {
                if (reasons.isEmpty() && e.found().isEmpty()) {
                    continue;
                }
                out.add(lenient, null, tySaid(e), e.loc());
            }
            first.addAll(out.out);
        }
        return parse.apply(taken);
    }

    // #end
    // ---------------- Actions for EBNF expansions ----------------

    /** A list under construction: a reversed linked list. */
    record TyBuilder(Object head, TyBuilder tail) {}

    static Object tyMFreeze(Object v) {
        int n = 0;
        TyBuilder b = (TyBuilder) v;
        for (TyBuilder c = b; c != null; c = c.tail()) {
            n++;
        }
        Object[] out = new Object[n];
        for (TyBuilder c = b; c != null; c = c.tail()) {
            out[--n] = c.head();
        }
        return Collections.unmodifiableList(Arrays.asList(out));
    }

    // ---------------- S-expressions (canonical form for cross-language tests) ----------------

    static String tySexpStr(String s) {
        StringBuilder b = new StringBuilder();
        b.append('"');
        s.codePoints().forEach(r -> {
            if (r == '"') {
                b.append("\\\"");
            } else if (r == '\\') {
                b.append("\\\\");
            } else if (r == '\n') {
                b.append("\\n");
            } else if (r == '\t') {
                b.append("\\t");
            } else if (r == '\r') {
                b.append("\\r");
            } else if (r < 0x20 || r == 0x7f) {
                b.append("\\u{").append(Integer.toHexString(r)).append('}');
            } else {
                b.appendCodePoint(r);
            }
        });
        b.append('"');
        return b.toString();
    }

    /** Formats a float like Python's repr (Double.toString gives the shortest digits since Java 19). */
    static String tySexpFloat(double f) {
        if (Double.isNaN(f)) {
            return "nan";
        }
        if (Double.isInfinite(f)) {
            return f > 0 ? "inf" : "-inf";
        }
        String s = Double.toString(Math.abs(f));
        boolean neg = f < 0 || (f == 0 && 1 / f < 0);
        // s is "123.456" or "1.23456E-5": collect the digits and the decimal exponent
        int exp = 0;
        int ei = s.indexOf('E');
        String mant = s;
        if (ei >= 0) {
            exp = Integer.parseInt(s.substring(ei + 1));
            mant = s.substring(0, ei);
        }
        int dot = mant.indexOf('.');
        String digits = mant.substring(0, dot) + mant.substring(dot + 1);
        exp += dot - 1;
        // strip leading zeros (0.001 -> 1 with exponent -3) and trailing zeros
        int lead = 0;
        while (lead < digits.length() - 1 && digits.charAt(lead) == '0') {
            lead++;
            exp--;
        }
        digits = digits.substring(lead);
        int end = digits.length();
        while (end > 1 && digits.charAt(end - 1) == '0') {
            end--;
        }
        digits = digits.substring(0, end);
        if (digits.equals("0")) {
            exp = 0;
        }
        // Double.toString gives at least two significant digits ("4.9E-324"), picking the closest
        // two-digit decimal when one digit would also identify the double: use one digit then, as
        // Python's shortest repr does ("5e-324")
        if (digits.length() == 2) {
            int d0 = digits.charAt(0) - '0', d1 = digits.charAt(1) - '0';
            int[] cands = d1 >= 5 ? new int[] {d0 + 1, d0} : new int[] {d0, d0 + 1};
            for (int c : cands) {
                int ce = exp;
                String cd = Integer.toString(c);
                if (c == 10) {
                    cd = "1";
                    ce++;
                }
                if (c > 0 && Double.parseDouble(cd + "e" + ce) == Math.abs(f)) {
                    digits = cd;
                    exp = ce;
                    break;
                }
            }
        }
        String out;
        if (exp < -4 || exp >= 16) {
            String m = digits.substring(0, 1);
            if (digits.length() > 1) {
                m += "." + digits.substring(1);
            }
            String sign = exp < 0 ? "-" : "+";
            String e = Integer.toString(Math.abs(exp));
            if (e.length() < 2) {
                e = "0" + e;
            }
            out = m + "e" + sign + e;
        } else if (exp < 0) {
            out = "0." + "0".repeat(-exp - 1) + digits;
        } else if (digits.length() <= exp + 1) {
            out = digits + "0".repeat(exp + 1 - digits.length()) + ".0";
        } else {
            out = digits.substring(0, exp + 1) + "." + digits.substring(exp + 1);
        }
        return neg ? "-" + out : out;
    }

    static String tySexpLoc(Loc l) {
        return "@" + l.start().line() + ":" + l.start().col() + "-" + l.end().line() + ":" + l.end().col();
    }

    /**
     * An S-expression that is being put together is a String, an Object[] of its parts, or what makes one, so that it takes
     * no stack for the levels of a value. (Not a String for each part, which would be copied once for each level around it.)
     */
    static Object tySexpOf(Object... parts) {
        return parts;
    }

    static Object tySexpLater(java.util.function.Supplier<Object> x) {
        return x;
    }

    static String tySexpText(Object x) {
        StringBuilder b = new StringBuilder();
        // What is left to write, the next on top
        java.util.ArrayDeque<Object> todo = new java.util.ArrayDeque<>();
        todo.push(x);
        while (!todo.isEmpty()) {
            Object y = todo.pop();
            if (y instanceof Object[] parts) {
                for (int i = parts.length - 1; i >= 0; i--) {
                    todo.push(parts[i]);
                }
            } else if (y instanceof java.util.function.Supplier<?> later) {
                todo.push(later.get());
            } else {
                b.append((String) y);
            }
        }
        return b.toString();
    }

    static <T> Object tySexpList(List<T> xs, java.util.function.Function<T, Object> f) {
        Object[] parts = new Object[2 * xs.size() + 2];
        parts[0] = "[";
        for (int i = 0; i < xs.size(); i++) {
            parts[2 * i + 1] = i > 0 ? " " : "";
            parts[2 * i + 2] = f.apply(xs.get(i));
        }
        parts[parts.length - 1] = "]";
        return parts;
    }

    static <T> Object tySexpOpt(Optional<T> x, java.util.function.Function<T, Object> f) {
        return x.isPresent() ? tySexpOf("(Some ", f.apply(x.get()), ")") : "None";
    }

    static Object tySexpParts(String open, String end, Object... parts) {
        Object[] out = new Object[2 * parts.length + 2];
        out[0] = open;
        for (int i = 0; i < parts.length; i++) {
            out[2 * i + 1] = " ";
            out[2 * i + 2] = parts[i];
        }
        out[out.length - 1] = end;
        return out;
    }

    static Object tySexpNode(String name, Object... parts) {
        return parts.length == 0 ? name : tySexpParts("(" + name, ")", parts);
    }

    static Object tySexpRecord(String name, Object... parts) {
        return tySexpParts("{" + name, "}", parts);
    }

    static Object tySexpSyntaxError(SyntaxError e) {
        return tySexpRecord("SyntaxError",
            ":loc " + tySexpLoc(e.loc()),
            ":message " + tySexpStr(e.message()),
            tySexpOf(":expected ", tySexpList(e.expected(), x -> tySexpStr(x))),
            ":found " + tySexpStr(e.found()));
    }

    /** A value whose static type is not known: the generated types first, then the built-in ones. */
    static Object tySexpAny(Object v, boolean top) {
        Object s = tySexpUser(v);
        if (s != null) {
            return s;
        }
        if (v == null) {
            return "None";
        }
        if (v instanceof Long n) {
            return Long.toString(n);
        }
        if (v instanceof Double d) {
            return tySexpFloat(d);
        }
        if (v instanceof Boolean b) {
            return b ? "true" : "false";
        }
        if (v instanceof String str) {
            return tySexpStr(str);
        }
        if (v instanceof Loc l) {
            return tySexpLoc(l);
        }
        if (v instanceof Unit) {
            return "()";
        }
        if (v instanceof SyntaxError e) {
            return tySexpSyntaxError(e);
        }
        if (v instanceof List<?> xs) {
            return tySexpList(xs, x -> tySexpAny(x, false));
        }
        if (v instanceof Map<?, ?> m) {
            return tySexpMap((Map<Object, Object>) m, x -> tySexpAny(x, false), x -> tySexpAny(x, false));
        }
        if (v instanceof Optional<?> o) {
            // A top-level option is shown as its value (as in the Python backend)
            if (top) {
                return o.isPresent() ? tySexpAny(o.get(), false) : "None";
            }
            return tySexpOpt(o, x -> tySexpAny(x, false));
        }
        throw new IllegalArgumentException("toSexp: unsupported value " + v.getClass().getName());
    }

    /** Converts a value to a canonical S-expression (automatic locations are omitted). A top-level option is shown as its value. */
    public static String toSexp(Object v) {
        return tySexpText(tySexpAny(v, true));
    }

    // ---------------------------------------------------------------------------
    // end of polypact runtime
    // ---------------------------------------------------------------------------

    // ---------------- Persistent maps ----------------

    /**
     * A persistent map ({@code Map<K, V>} in the spec): {@code set} and {@code remove} return a new
     * map and leave this one unchanged. The versions of a map share one {@code HashMap}: the newest
     * holds it, and each older one holds the change that turns it back into that version. Using an
     * older version moves the table back to it ("rerooting", DESIGN §3.5), so the usual use, where
     * only the newest version is used again, costs one hash table operation. Not thread-safe: even
     * reading a version can change the shared table.
     */
    public static final class Map<K, V> {
        private HashMap<K, V> root; // the data, in the version that holds it
        private K key; // otherwise: this version is next's with key bound to old (or absent: !had)
        private V old;
        private boolean had;
        private Map<K, V> next;

        private Map(HashMap<K, V> root) {
            this.root = root;
        }

        /** The empty map. */
        public static <K, V> Map<K, V> empty() {
            return new Map<>(new HashMap<>());
        }

        private HashMap<K, V> data() {
            if (root != null) {
                return root;
            }
            ArrayList<Map<K, V>> path = new ArrayList<>();
            Map<K, V> n = this;
            while (n.root == null) {
                path.add(n);
                n = n.next;
            }
            HashMap<K, V> d = n.root;
            for (int i = path.size() - 1; i >= 0; i--) {
                Map<K, V> v = path.get(i);
                Map<K, V> nxt = v.next;
                boolean curHad = d.containsKey(v.key);
                V cur = d.get(v.key);
                if (v.had) {
                    d.put(v.key, v.old);
                } else {
                    d.remove(v.key);
                }
                nxt.root = null;
                nxt.key = v.key;
                nxt.old = cur;
                nxt.had = curHad;
                nxt.next = v;
                v.root = d;
                v.key = null;
                v.old = null;
                v.next = null;
            }
            return d;
        }

        /** The value of k, if any. */
        public Optional<V> get(K k) {
            HashMap<K, V> d = data();
            return d.containsKey(k) ? Optional.of(d.get(k)) : Optional.empty();
        }

        /** Whether k has a value. */
        public boolean containsKey(K k) {
            return data().containsKey(k);
        }

        private Map<K, V> with(K k, V v, boolean remove) {
            HashMap<K, V> d = data();
            boolean had = d.containsKey(k);
            if (remove && !had) {
                return this;
            }
            V prev = remove ? d.remove(k) : d.put(k, v);
            Map<K, V> n = new Map<>(d);
            this.root = null;
            this.key = k;
            this.old = prev;
            this.had = had;
            this.next = n;
            return n;
        }

        /** This map with k bound to v. */
        public Map<K, V> set(K k, V v) {
            return with(k, v, false);
        }

        /** This map without k. */
        public Map<K, V> remove(K k) {
            return with(k, null, true);
        }

        /** The number of entries. */
        public int size() {
            return data().size();
        }

        /**
         * The keys in order: integers by value, strings by code point (the byte order of UTF-8, not
         * String.compareTo), false before true, enum constants in declaration order.
         */
        public List<K> keys() {
            ArrayList<K> ks = new ArrayList<>(data().keySet());
            ks.sort(tyKeyOrder());
            return Collections.unmodifiableList(ks);
        }

        /** Equal if the entries are. */
        @Override
        public boolean equals(Object other) {
            return other instanceof Map<?, ?> o && data().equals(o.data());
        }

        @Override
        public int hashCode() {
            return data().hashCode();
        }

        @Override
        public String toString() {
            StringBuilder b = new StringBuilder("{");
            for (K k : keys()) {
                if (b.length() > 1) {
                    b.append(", ");
                }
                b.append(k).append('=').append(data().get(k));
            }
            return b.append('}').toString();
        }
    }

    static <K> java.util.Comparator<K> tyKeyOrder() {
        return (a, b) -> {
            if (a instanceof String x && b instanceof String y) {
                return tyCompareCodePoints(x, y);
            }
            return ((Comparable<Object>) a).compareTo(b);
        };
    }

    static int tyCompareCodePoints(String a, String b) {
        int i = 0, j = 0;
        while (i < a.length() && j < b.length()) {
            int x = a.codePointAt(i), y = b.codePointAt(j);
            if (x != y) {
                return Integer.compare(x, y);
            }
            i += Character.charCount(x);
            j += Character.charCount(y);
        }
        return Boolean.compare(i < a.length(), j < b.length());
    }

    static <K, V> Object tySexpMap(Map<K, V> m, java.util.function.Function<K, Object> sk, java.util.function.Function<V, Object> sv) {
        List<Object> parts = new ArrayList<>();
        for (K k : m.keys()) {
            parts.add(tySexpOf("(", sk.apply(k), " ", sv.apply(m.get(k).get()), ")"));
        }
        return tySexpParts("(Map", ")", parts.toArray());
    }
