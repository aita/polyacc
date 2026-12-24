// ---------------- Functions on strings ----------------
// Only in parsers whose spec uses them. Positions count characters.

func tyStrLen(s string) int64 { return int64(utf8.RuneCountInString(s)) }

// tySlice: the characters from..to; negative positions count from the end, and those outside are the
// nearest ones inside
func tySlice(s string, from, to int64) string {
	if from < 0 || to < 0 {
		n := tyStrLen(s)
		if from < 0 {
			from = max(from+n, 0)
		}
		if to < 0 {
			to = max(to+n, 0)
		}
	}
	if from >= to {
		return ""
	}
	i, lo, hi := int64(0), len(s), len(s)
	for k := range s {
		if i == from {
			lo = k
		}
		if i == to {
			hi = k
			break
		}
		i++
	}
	return s[lo:hi]
}

func tyReplace(s, from, to string) string {
	if from == "" {
		return s
	}
	return strings.ReplaceAll(s, from, to)
}

const tySpace = " \t\n\r\v\f"

func tyTrim(s string) string      { return strings.Trim(s, tySpace) }
func tyTrimStart(s string) string { return strings.TrimLeft(s, tySpace) }
func tyTrimEnd(s string) string   { return strings.TrimRight(s, tySpace) }

// tyRecase: s with the ASCII letters from..from+25 in the other case
func tyRecase(s string, from byte) string {
	b := []byte(s)
	for i, c := range b {
		if c >= from && c <= from+25 {
			b[i] = c ^ 0x20
		}
	}
	return string(b)
}

func tyToLower(s string) string { return tyRecase(s, 'A') }
func tyToUpper(s string) string { return tyRecase(s, 'a') }

func tySplit(s, sep string) []string {
	if sep == "" {
		return []string{s}
	}
	return strings.Split(s, sep)
}

func tyIntOfBase(s string, base int64, loc Loc) int64 {
	if base < 2 || base > 36 {
		panic(&tyActionError{tyMsg("parse_int: the base {0} is not between 2 and 36", strconv.FormatInt(base, 10)), loc})
	}
	n, err := strconv.ParseInt(s, int(base), 64)
	if strings.HasPrefix(s, "+") || err != nil && errors.Is(err, strconv.ErrSyntax) {
		panic(&tyActionError{tyMsg("parse_int: invalid integer {0}", tyPyRepr(s)), loc})
	}
	if err != nil {
		panic(&tyActionError{tyMsg("parse_int: integer out of range {0}", tyPyRepr(s)), loc})
	}
	return n
}

// tyHexFloat: [-+]?(0x)?H*(.H*)?(p[-+]?D+)? with a digit, to the nearest number
func tyHexFloat(s string, loc Loc) float64 {
	t := strings.TrimLeft(s, "+-")
	sign := s[:len(s)-len(t)]
	if strings.HasPrefix(t, "0x") || strings.HasPrefix(t, "0X") {
		t = t[2:]
	}
	if !strings.ContainsAny(t, "pP") {
		t += "p0"
	}
	f, err := strconv.ParseFloat(sign+"0x"+t, 64)
	if len(sign) > 1 || strings.Contains(s, "_") || err != nil && !errors.Is(err, strconv.ErrRange) {
		panic(&tyActionError{tyMsg("parse_float: invalid float {0}", tyPyRepr(s)), loc})
	}
	return f
}

// tyHexDigits: the number of the first n characters of s, all of them hexadecimal digits
func tyHexDigits(s string, n int) (rune, bool) {
	if n < 1 || n > len(s) {
		return 0, false
	}
	v := rune(0)
	for i := 0; i < n; i++ {
		d := strings.IndexByte("0123456789abcdef", s[i]|0x20)
		if d < 0 || s[i] < '0' {
			return 0, false
		}
		v = v<<4 | rune(d)
	}
	return v, true
}

func tyUnescape(s string, loc Loc) string {
	var out strings.Builder
	for {
		i := strings.IndexByte(s, '\\')
		if i < 0 {
			out.WriteString(s)
			return out.String()
		}
		out.WriteString(s[:i])
		s = s[i+1:]
		_, w := utf8.DecodeRuneInString(s)
		name := s[:w]
		s = s[w:]
		var c rune
		ok, n := true, 0
		switch name {
		case "n":
			c = '\n'
		case "t":
			c = '\t'
		case "r":
			c = '\r'
		case "0":
			c = 0
		case "a":
			c = '\a'
		case "b":
			c = '\b'
		case "f":
			c = '\f'
		case "v":
			c = '\v'
		case "/", "\\", "\"", "'", "`":
			c = rune(name[0])
		case "x":
			n = 2
			c, ok = tyHexDigits(s, n)
		case "u":
			if strings.HasPrefix(s, "{") {
				k := strings.IndexByte(s, '}')
				c, ok = tyHexDigits(s[1:], k-1)
				ok = ok && k <= 7
				n = k + 1
				break
			}
			n = 4
			c, ok = tyHexDigits(s, n)
			if ok && c>>10 == 0x36 && strings.HasPrefix(s[4:], "\\u") {
				if l, low := tyHexDigits(s[6:], 4); low && l>>10 == 0x37 {
					c = 0x10000 + (c&0x3FF)<<10 + l&0x3FF
					n = 10
				}
			}
		default:
			ok = false
		}
		if !ok || !utf8.ValidRune(c) {
			panic(&tyActionError{tyMsg("unescape: invalid escape {0}", tyPyRepr("\\"+name)), loc})
		}
		out.WriteRune(c)
		s = s[n:]
	}
}
