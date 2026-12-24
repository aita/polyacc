    // ---------------- Functions on strings ----------------
    // Only in parsers whose spec uses them. Positions count characters (code points).

    static long tyStrLen(String s) {
        return s.codePointCount(0, s.length());
    }

    /** The place in s of position k: from the end if it is negative, and the nearest one inside. */
    static int tyPlace(String s, long k) {
        long n = tyStrLen(s);
        long p = Math.max(0, Math.min(k < 0 ? k + n : k, n));
        return s.offsetByCodePoints(0, (int) p);
    }

    static String tySlice(String s, long from, long to) {
        int i = tyPlace(s, from), j = tyPlace(s, to);
        return i < j ? s.substring(i, j) : "";
    }

    static String tyReplace(String s, String from, String to) {
        return from.isEmpty() ? s : s.replace(from, to);
    }

    static boolean tyIsSpace(char c) {
        return c == ' ' || (c >= '\t' && c <= '\r');
    }

    static String tyTrimStart(String s) {
        int i = 0;
        while (i < s.length() && tyIsSpace(s.charAt(i))) {
            i++;
        }
        return s.substring(i);
    }

    static String tyTrimEnd(String s) {
        int i = s.length();
        while (i > 0 && tyIsSpace(s.charAt(i - 1))) {
            i--;
        }
        return s.substring(0, i);
    }

    static String tyTrim(String s) {
        return tyTrimEnd(tyTrimStart(s));
    }

    /** s with the ASCII letters from..from+25 in the other case. */
    static String tyRecase(String s, char from) {
        char[] cs = s.toCharArray();
        for (int i = 0; i < cs.length; i++) {
            if (cs[i] >= from && cs[i] <= from + 25) {
                cs[i] ^= 0x20;
            }
        }
        return new String(cs);
    }

    static String tyToLower(String s) {
        return tyRecase(s, 'A');
    }

    static String tyToUpper(String s) {
        return tyRecase(s, 'a');
    }

    static List<String> tySplit(String s, String sep) {
        if (sep.isEmpty()) {
            return List.of(s);
        }
        ArrayList<String> out = new ArrayList<>();
        int i = 0;
        for (int j; (j = s.indexOf(sep, i)) >= 0; i = j + sep.length()) {
            out.add(s.substring(i, j));
        }
        out.add(s.substring(i));
        return Collections.unmodifiableList(out);
    }

    /** The value of an ASCII digit in a base, or -1. */
    static int tyDigit(char c, int base) {
        return c < 0x80 ? Character.digit(c, base) : -1;
    }

    static long tyIntOfBase(String s, long base, Loc loc) {
        if (base < 2 || base > 36) {
            throw new TyActionFailure(tyMsg("parse_int: the base {0} is not between 2 and 36", Long.toString(base)), loc);
        }
        int from = s.startsWith("-") ? 1 : 0;
        boolean ok = s.length() > from;
        for (int i = from; ok && i < s.length(); i++) {
            ok = tyDigit(s.charAt(i), (int) base) >= 0;
        }
        if (!ok) {
            throw new TyActionFailure(tyMsg("parse_int: invalid integer {0}", tyPyRepr(s)), loc);
        }
        try {
            return Long.parseLong(s, (int) base);
        } catch (NumberFormatException e) {
            throw new TyActionFailure(tyMsg("parse_int: integer out of range {0}", tyPyRepr(s)), loc);
        }
    }

    /** [-+]?(0x)?H*(.H*)?(p[-+]?D+)? with a digit, to the nearest number. */
    static double tyHexFloat(String s, Loc loc) {
        int n = s.length(), i = 0, digits = 0;
        if (i < n && (s.charAt(i) == '+' || s.charAt(i) == '-')) {
            i++;
        }
        String sign = s.substring(0, i);
        if (s.startsWith("0x", i) || s.startsWith("0X", i)) {
            i += 2;
        }
        int from = i;
        for (; i < n && tyDigit(s.charAt(i), 16) >= 0; i++) {
            digits++;
        }
        if (i < n && s.charAt(i) == '.') {
            for (i++; i < n && tyDigit(s.charAt(i), 16) >= 0; i++) {
                digits++;
            }
        }
        String number = s.substring(from, i), exp = "0";
        boolean ok = digits > 0;
        if (ok && i < n) {
            exp = s.substring(i + 1);
            ok = (s.charAt(i) | 0x20) == 'p' && tyIsDigits(exp, exp.startsWith("+") || exp.startsWith("-") ? 1 : 0);
        }
        if (!ok) {
            throw new TyActionFailure(tyMsg("parse_float: invalid float {0}", tyPyRepr(s)), loc);
        }
        return Double.parseDouble(sign + "0x" + number + "p" + exp);
    }

    /** The number of the characters i..j of s, all of them hexadecimal digits, or -1. */
    static int tyHexDigits(String s, int i, int j) {
        if (i >= j || j > s.length()) {
            return -1;
        }
        int v = 0;
        for (; i < j; i++) {
            int d = tyDigit(s.charAt(i), 16);
            if (d < 0) {
                return -1;
            }
            v = v << 4 | d;
        }
        return v;
    }

    static String tyUnescape(String s, Loc loc) {
        StringBuilder out = new StringBuilder();
        int i = 0;
        for (int j; (j = s.indexOf('\\', i)) >= 0; ) {
            out.append(s, i, j);
            i = j + 1;
            int name = i < s.length() ? s.codePointAt(i) : -1;
            i += name < 0 ? 0 : Character.charCount(name);
            int c = -1;
            switch (name) {
                case 'n' -> c = '\n';
                case 't' -> c = '\t';
                case 'r' -> c = '\r';
                case '0' -> c = 0;
                case 'a' -> c = 7;
                case 'b' -> c = '\b';
                case 'f' -> c = '\f';
                case 'v' -> c = 11;
                case '/', '\\', '"', '\'', '`' -> c = name;
                case 'x' -> {
                    c = tyHexDigits(s, i, i + 2);
                    i += 2;
                }
                case 'u' -> {
                    if (s.startsWith("{", i)) {
                        int k = s.indexOf('}', i);
                        c = k - i > 7 ? -1 : tyHexDigits(s, i + 1, k);
                        i = k + 1;
                    } else {
                        c = tyHexDigits(s, i, i + 4);
                        i += 4;
                        int l = s.startsWith("\\u", i) ? tyHexDigits(s, i + 2, i + 6) : -1;
                        if (c >> 10 == 0x36 && l >> 10 == 0x37) {
                            c = Character.toCodePoint((char) c, (char) l);
                            i += 6;
                        }
                    }
                }
                default -> { }
            }
            if (c < 0 || c > 0x10FFFF || (c >= 0xD800 && c <= 0xDFFF)) {
                throw new TyActionFailure(tyMsg("unescape: invalid escape {0}", tyPyRepr("\\" + (name < 0 ? "" : Character.toString(name)))), loc);
            }
            out.appendCodePoint(c);
        }
        return out.append(s, i, s.length()).toString();
    }
