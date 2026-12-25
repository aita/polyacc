// ---------------------------------------------------------------------------
// polypact runtime (Go). Generated code; do not edit.
// ---------------------------------------------------------------------------

// Pos is a source position. Offset is a UTF-8 byte offset; Line / Col are 1-based (Col counts characters).
type Pos struct {
	Offset int
	Line   int
	Col    int
}

func (p Pos) String() string { return strconv.Itoa(p.Line) + ":" + strconv.Itoa(p.Col) }

// Loc is a half-open range [Start, End).
type Loc struct {
	Start Pos
	End   Pos
}

func (l Loc) String() string { return l.Start.String() + "-" + l.End.String() }

// StartPos is the position of the first character.
var StartPos = Pos{0, 1, 1}

// NoLoc is the empty location at the start of the input.
var NoLoc = Loc{StartPos, StartPos}

// tyLocOr is l, or NoLoc for the zero Loc (the automatic location of a node built without one).
func tyLocOr(l Loc) Loc {
	if l == (Loc{}) {
		return NoLoc
	}
	return l
}

// SyntaxError is one lexical, syntax, or semantic-action error.
// It is also the value of the `error` symbol in actions (the spec type `SyntaxError`).
// Found is the display name of the offending token ("" for action errors).
type SyntaxError struct {
	Loc      Loc
	Message  string
	Expected []string
	Found    string
	// #if locale
	// The message for MessageIn: its template and arguments
	source string
	// #end
}

func (e *SyntaxError) Error() string { return e.Loc.Start.String() + ": " + e.Message }

// #if locale
// MessageIn is the message in a language of Locales. What that does not translate stays English.
func (e *SyntaxError) MessageIn(locale string) string {
	return tyRender(tySaid(e), tyLocales[locale])
}

// #end

// tyError is an error with a message that tyText or tyMsg made.
func tyError(loc Loc, message string, expected []string, found string) *SyntaxError {
	// #if locale
	return &SyntaxError{loc, tyRender(message, nil), expected, found, message}
	// #end
	// #if !locale
	return &SyntaxError{loc, message, expected, found}
	// #end
}

// tySaid is the message of an error as an argument of another.
func tySaid(e *SyntaxError) string {
	// #if locale
	if e.source != "" {
		return e.source
	}
	// #end
	return tyText(e.Message)
}

// tyFill is a template with its arguments in place of {0}, {1}, ...; {{0} stands for the text {0}.
func tyFill(template string, args []string) string {
	var b strings.Builder
	for i := 0; i < len(template); i++ {
		if template[i] == '{' {
			j := i + 1
			quoted := j < len(template) && template[j] == '{'
			if quoted {
				j++
			}
			k, from := 0, j
			for ; j < len(template) && template[j] >= '0' && template[j] <= '9'; j++ {
				k = min(k*10+int(template[j]-'0'), len(args))
			}
			if j > from && j < len(template) && template[j] == '}' {
				if quoted {
					b.WriteString(template[i+1 : j+1])
				} else if k < len(args) {
					b.WriteString(args[k])
				} else {
					b.WriteString(template[i : j+1])
				}
				i = j
				continue
			}
		}
		b.WriteByte(template[i])
	}
	return b.String()
}

// #if locale
// tyRender makes a message from its source, which keeps what MessageIn translates apart from the rest:
// \1 t \3 is the message t, \1 t \2 a \2 b \3 the template t with the arguments a and b, which are sources
// too. What is outside of them is the same in all languages. \1 to \4 themselves are written as \4 and A to D.
func tyRender(source string, table map[string]string) string {
	open := [][]string{{""}}
	for from, i := 0, 0; ; i++ {
		if i < len(source) && (source[i] == 0 || source[i] > 4) {
			continue
		}
		top := open[len(open)-1]
		top[len(top)-1] += source[from:i]
		if i == len(source) {
			return top[0]
		}
		switch source[i] {
		case 1:
			open = append(open, []string{""})
		case 2:
			open[len(open)-1] = append(top, "")
		case 3:
			t := top[0]
			if x, ok := table[t]; ok {
				t = x
			}
			if len(top) > 1 {
				t = tyFill(t, top[1:])
			}
			open = open[:len(open)-1]
			top = open[len(open)-1]
			top[len(top)-1] += t
		case 4:
			i++
			top[len(top)-1] += string(rune(source[i] & 7))
		}
		from = i + 1
	}
}

var tyQuoted = strings.NewReplacer("\x01", "\x04A", "\x02", "\x04B", "\x03", "\x04C", "\x04", "\x04D")

// #end
// tyQuote is text that is not translated, as an argument of tyMsg.
func tyQuote(s string) string {
	// #if locale
	s = tyQuoted.Replace(s)
	// #end
	return s
}

// tyText is a message or a name without arguments.
func tyText(s string) string {
	// #if locale
	s = "\x01" + tyQuote(s) + "\x03"
	// #end
	return s
}

// tyMsg is a message: a template and its arguments, from tyMsg, tyText and tyQuote.
func tyMsg(template string, args ...string) string {
	// #if locale
	return "\x01" + template + "\x02" + strings.Join(args, "\x02") + "\x03"
	// #end
	// #if !locale
	return tyFill(template, args)
	// #end
}

// Level is the level of a report of a `#[check]` function. LevelDefault, in Levels, keeps the
// level the check function reports a diagnostic at.
type Level int

const (
	LevelDefault Level = iota
	LevelNone
	LevelWarning
	LevelError
)

func (l Level) String() string {
	switch l {
	case LevelNone:
		return "none"
	case LevelWarning:
		return "warning"
	case LevelError:
		return "error"
	}
	return "default"
}

// DiagnosticInfo is a `diagnostic` declaration: its code ("" if it has none) and its name in
// kebab-case (`duplicate-case`).
type DiagnosticInfo struct {
	Code string
	Name string
}

// Report is what a `#[check]` function reported (`error(d, msg, loc: l)`): the level (never
// LevelNone), the diagnostic if one was given (else nil), the message and where.
type Report struct {
	Level      Level
	Diagnostic any
	Message    string
	Loc        Loc
	// #if locale
	source string
	// #end
}

// #if locale
// MessageIn is SyntaxError.MessageIn.
func (r Report) MessageIn(locale string) string { return tyRender(r.source, tyLocales[locale]) }

// #end

// tyReporter collects the reports of a check function; levelOf gives the level a diagnostic is
// overridden to (LevelDefault: none).
type tyReporter struct {
	levelOf func(any) Level
	out     []Report
}

// level: the level of a report of d at level, overridden by the levels (LevelNone: dropped)
func (r *tyReporter) level(level Level, d any) Level {
	if d != nil && r.levelOf != nil {
		if l := r.levelOf(d); l != LevelDefault {
			return l
		}
	}
	return level
}

// add records a report at the level that level() gave (the message is built only then)
func (r *tyReporter) add(level Level, d any, message string, loc Loc) {
	// #if locale
	r.out = append(r.out, Report{level, d, tyRender(message, nil), loc, message})
	// #end
	// #if !locale
	r.out = append(r.out, Report{level, d, message, loc})
	// #end
}

// tyRunCheck runs a check function with a collector of reports; an error raised in it (`fail`)
// is the last report.
func tyRunCheck(levelOf func(any) Level, f func(r *tyReporter)) (out []Report) {
	r := &tyReporter{levelOf: levelOf}
	defer func() {
		if p := recover(); p != nil {
			switch e := p.(type) {
			case *tyActionError:
				r.add(LevelError, nil, e.message, e.loc)
			case *ActionError:
				r.add(LevelError, nil, tyText(e.Message), NoLoc)
			default:
				panic(p)
			}
			out = r.out
		}
	}()
	f(r)
	return r.out
}

// ParseError is what is wrong with the input. Errors are the syntax errors in input order: a parser
// goes on after an error to find the others. Diagnostics holds what the start rule's `#[check]`
// function reported, in the order it reported them. HasValue tells whether the parse function
// returned a value all the same. With syntax errors it does so only if the grammar says how to go on
// with one (`error` rules, `#[repair]`).
type ParseError struct {
	Errors      []*SyntaxError
	Diagnostics []Report
	HasValue    bool
}

// Error is the first syntax error, or if there is none the first error-level report, and how many
// more there are.
func (e *ParseError) Error() string {
	msg := ""
	n := len(e.Errors)
	if n > 0 {
		msg = e.Errors[0].Error()
	}
	for _, r := range e.Diagnostics {
		if r.Level == LevelError {
			if n == 0 {
				msg = r.Loc.Start.String() + ": " + r.Message
			}
			n++
		}
	}
	switch {
	case n == 2:
		msg += " (and 1 more error)"
	case n > 2:
		msg += " (and " + strconv.Itoa(n-1) + " more errors)"
	}
	return msg
}

// #if locale
// MessageIn is Error() in a language of Locales.
func (e *ParseError) MessageIn(locale string) string {
	msg := ""
	var loc Loc
	n := len(e.Errors)
	if n > 0 {
		msg, loc = tySaid(e.Errors[0]), e.Errors[0].Loc
	}
	for _, r := range e.Diagnostics {
		if r.Level == LevelError {
			if n == 0 {
				msg, loc = r.source, r.Loc
			}
			n++
		}
	}
	switch {
	case n == 2:
		msg = tyMsg("{0} (and 1 more error)", msg)
	case n > 2:
		msg = tyMsg("{0} (and {1} more errors)", msg, strconv.Itoa(n-1))
	}
	return loc.Start.String() + ": " + tyRender(msg, tyLocales[locale])
}

// #end
// Unwrap returns the syntax errors.
func (e *ParseError) Unwrap() []error {
	out := make([]error, len(e.Errors))
	for i, x := range e.Errors {
		out[i] = x
	}
	return out
}

// tyResult is what a parse function returns: the value v, if ok, and what is wrong, if anything is.
// check (nil: none) runs the check function, and out (nil: none) gets the reports.
//
// #if dialects
// first: reports to add before them.
// #end
func tyResult[T any](
	v any, ok bool, errs []*SyntaxError, check func(v T) []Report, out *[]Report,
	// #if dialects
	first ...Report,
	// #end
) (T, error) {
	value := tyAs[T](v)
	var reports []Report
	if ok && check != nil {
		reports = check(value)
	}
	// #if dialects
	reports = append(first, reports...)
	// #end
	if out != nil {
		*out = reports
	}
	failed := len(errs) > 0
	for _, r := range reports {
		failed = failed || r.Level == LevelError
	}
	if failed {
		return value, &ParseError{errs, reports, ok}
	}
	return value, nil
}

// Token is one token. Kind is a TokenKind value; Kind 1 (ERROR) carries a *SyntaxError.
type Token struct {
	Kind  int
	Value any
	Loc   Loc
	Text  string
}

// tyActionError is an error with a message that tyText or tyMsg made.
type tyActionError struct {
	message string
	loc     Loc
}

// ActionError can be panicked by extern implementations to report an error at the current rule.
type ActionError struct{ Message string }

// tyExternAt calls an extern whose errors are at loc.
func tyExternAt[T any](loc Loc, call func() T) T {
	defer func() {
		switch e := recover().(type) {
		case nil:
		case *ActionError:
			panic(&tyActionError{tyText(e.Message), loc})
		default:
			panic(e)
		}
	}()
	return call()
}

// tyAs converts a stack value to its static type (nil becomes the zero value).
func tyAs[T any](v any) T {
	if v == nil {
		var z T
		return z
	}
	return v.(T)
}

func tyPtr[T any](v T) *T { return &v }

// tyWithLoc: x at another location, which is evaluated first
func tyWithLoc[T interface{ tyAt(Loc) T }](loc Loc, x T) T { return x.tyAt(loc) }

// tyStack is a list that tyCons made: items[low:]. A list may be used as a stack, which grows at
// its front: items may have room there, and an element prepended to the newest list in it goes
// there. run: how many elements were prepended in a row to make it.
type tyStack[T any] struct {
	items []T
	low   int
	run   int
}

// tyStacks holds the last lists that tyCons made, which it finds by their first element. A table
// is used by one goroutine at a time, and a list is in one table only.
type tyStacks struct {
	stacks [8]any
	next   int
}

var tyStackPool = sync.Pool{New: func() any { return new(tyStacks) }}

// tyCons returns the list of h and the elements of t. It leaves t as it is, and so does append on
// the result: its capacity is its length.
func tyCons[T any](h T, t []T) []T {
	if len(t) >= 8 {
		s := tyStackPool.Get().(*tyStacks)
		r := tyPush(s, h, t)
		tyStackPool.Put(s)
		return r
	}
	r := make([]T, 0, len(t)+1)
	r = append(r, h)
	return append(r, t...)
}

func tyPush[T any](s *tyStacks, h T, t []T) []T {
	n := len(t)
	for _, x := range s.stacks {
		k, ok := x.(*tyStack[T])
		if !ok || len(k.items)-k.low != n || &k.items[k.low] != &t[0] {
			continue
		}
		if k.low == 0 {
			// Room for twice as many elements as were prepended in a row (none for a new list), and
			// at most for n: a stack takes amortized constant time, and other lists have no room
			room := 2 * k.run
			if room > n {
				room = n
			}
			items := make([]T, room+1+n)
			copy(items[room+1:], t)
			k.items, k.low = items, room+1
		}
		// The element is written once, so older lists never change
		k.low--
		k.run++
		k.items[k.low] = h
		return k.items[k.low : k.low+n+1 : k.low+n+1]
	}
	items := make([]T, n+1)
	items[0] = h
	copy(items[1:], t)
	s.stacks[s.next] = &tyStack[T]{items, 0, 1}
	s.next = (s.next + 1) % len(s.stacks)
	return items
}

func tyAppend[T any](a, b []T) []T {
	r := make([]T, 0, len(a)+len(b))
	r = append(r, a...)
	return append(r, b...)
}

func tyRev[T any](a []T) []T {
	r := make([]T, len(a))
	for i, x := range a {
		r[len(a)-1-i] = x
	}
	return r
}

func tyConcat(a []string) string { return strings.Join(a, "") }

func tyStringOfInt(n int64) string { return strconv.FormatInt(n, 10) }

// +, - and * wrap (these functions are for constant operands, which Go would evaluate at compile
// time, where an overflow is an error)
func tyIntAdd(a, b int64) int64 { return a + b }

func tyIntSub(a, b int64) int64 { return a - b }

func tyIntMul(a, b int64) int64 { return a * b }

// The integer operators that can fail (DESIGN §3.5): `/` truncates toward zero, `%` has the sign
// of a, `>>` is arithmetic; a zero divisor, the smallest integer divided by -1 and a shift count
// outside 0..63 are errors.
func tyIntDiv(a, b int64, loc Loc) int64 {
	if b == 0 {
		panic(&tyActionError{tyText("division by zero"), loc})
	}
	if b == -1 && a == math.MinInt64 {
		panic(&tyActionError{tyText("integer overflow in division"), loc})
	}
	return a / b
}

func tyIntRem(a, b int64, loc Loc) int64 {
	if b == 0 {
		panic(&tyActionError{tyText("division by zero"), loc})
	}
	if b == -1 {
		return 0
	}
	return a % b
}

func tyIntShl(a, b int64, loc Loc) int64 {
	if b < 0 || b > 63 {
		panic(&tyActionError{tyMsg("shift count out of range: {0}", strconv.FormatInt(b, 10)), loc})
	}
	return a << uint(b)
}

func tyIntShr(a, b int64, loc Loc) int64 {
	if b < 0 || b > 63 {
		panic(&tyActionError{tyMsg("shift count out of range: {0}", strconv.FormatInt(b, 10)), loc})
	}
	return a >> uint(b)
}

// tyChars: the characters of s (an invalid UTF-8 byte gives U+FFFD)
func tyChars(s string) []string {
	out := []string{}
	for _, r := range s {
		out = append(out, string(r))
	}
	return out
}

func tyCharCode(s string) int64 {
	for _, r := range s {
		return int64(r)
	}
	return -1
}

func tyCharOf(n int64) string {
	if n < 0 || n > 0x10FFFF || (n >= 0xD800 && n <= 0xDFFF) {
		return "\uFFFD"
	}
	return string(rune(n))
}

func tyIsDigits(s string) bool {
	if s == "" {
		return false
	}
	for i := 0; i < len(s); i++ {
		if s[i] < '0' || s[i] > '9' {
			return false
		}
	}
	return true
}

func tyIntOfString(s string, loc Loc) int64 {
	d := strings.TrimPrefix(s, "-")
	if !tyIsDigits(d) {
		panic(&tyActionError{tyMsg("parse_int: invalid integer {0}", tyPyRepr(s)), loc})
	}
	n, err := strconv.ParseInt(s, 10, 64)
	if err != nil {
		panic(&tyActionError{tyMsg("parse_int: integer out of range {0}", tyPyRepr(s)), loc})
	}
	return n
}

func tyFloatOfString(s string, loc Loc) float64 {
	t := strings.TrimLeft(s, "+-")
	if len(t) < len(s)-1 || !tyIsFloatSyntax(t) {
		panic(&tyActionError{tyMsg("parse_float: invalid float {0}", tyPyRepr(s)), loc})
	}
	f, err := strconv.ParseFloat(s, 64)
	if err != nil && !strings.Contains(err.Error(), "range") {
		panic(&tyActionError{tyMsg("parse_float: invalid float {0}", tyPyRepr(s)), loc})
	}
	return f
}

// [0-9]+(\.[0-9]*)? | \.[0-9]+, then an optional exponent
func tyIsFloatSyntax(s string) bool {
	i := 0
	digits := func() int {
		j := i
		for i < len(s) && s[i] >= '0' && s[i] <= '9' {
			i++
		}
		return i - j
	}
	m := digits()
	if i < len(s) && s[i] == '.' {
		i++
		m += digits()
	}
	if m == 0 {
		return false
	}
	if i < len(s) && (s[i] == 'e' || s[i] == 'E') {
		i++
		if i < len(s) && (s[i] == '+' || s[i] == '-') {
			i++
		}
		if digits() == 0 {
			return false
		}
	}
	return i == len(s)
}

// tyPyRepr quotes a string the way Python's repr does (for messages identical across languages).
func tyPyRepr(s string) string {
	q := byte('\'')
	if strings.ContainsRune(s, '\'') && !strings.ContainsRune(s, '"') {
		q = '"'
	}
	var b strings.Builder
	b.WriteByte(q)
	for _, r := range s {
		switch {
		case r == '\\':
			b.WriteString(`\\`)
		case r == rune(q):
			b.WriteByte('\\')
			b.WriteRune(r)
		case r == '\n':
			b.WriteString(`\n`)
		case r == '\t':
			b.WriteString(`\t`)
		case r == '\r':
			b.WriteString(`\r`)
		case r < 0x20 || r == 0x7f:
			b.WriteString(`\x` + tyHex2(int(r)))
		case r == utf8.RuneError:
			b.WriteRune(0xFFFD)
		default:
			b.WriteRune(r)
		}
	}
	b.WriteByte(q)
	return b.String()
}

func tyHex2(n int) string {
	const h = "0123456789abcdef"
	return string([]byte{h[n>>4], h[n&15]})
}

// tyCovered is the location of the symbols of a right-hand side: from the first that is not empty to the last.
func tyCovered(locs []Loc) Loc {
	end := locs[len(locs)-1].End
	for i := range locs {
		if locs[i].Start != locs[i].End {
			return Loc{locs[i].Start, end}
		}
	}
	return Loc{end, end}
}

// tyRangeLoc is the location covered by right-hand side [lo, hi). If empty, the end of the preceding symbol.
func tyRangeLoc(locs []Loc, lo, hi int, loc Loc) Loc {
	if lo < hi {
		return tyCovered(locs[lo:hi])
	}
	p := loc.Start
	if lo > 0 {
		p = locs[lo-1].End
	}
	return Loc{p, p}
}

// ---------------- Lexing ----------------

type tyConverter func(s string, loc Loc, x Externs) any

// The number types of the tables (tyLexClass, tyActBase, ...) are the narrowest that fit; they are
// defined before the runtime.

// tyLexTables is one DFA for the lexers of all configurations, which differ in the start state.
// State 0 is dead.
type tyLexTables struct {
	byteClass  []tyLexClass
	numClasses int
	trans      []tyLexTrans
	// 0: not accepting, 1: skip, >= 2: terminal
	accept  []tyLexAccept
	start   int
	convert map[int]tyConverter
	//@if kept
	// The first kind of a kept skip
	kinds int
	//@end
	//@if contexts
	// Of the codes in accept from specialFrom on: the kind, the code for convert, and what happens to
	// the lexical context (0: nothing, 1: leave it, 2 + c: enter context c)
	specialFrom int
	special     [][3]int
	// By context: where its tokens start, and what messages call it ("" for main)
	starts   []int
	contexts []string
	//@end
}

//@if kept
// SkippedText is a piece of the input that a `skip` with a name matched.
type SkippedText struct {
	Kind int
	Text string
	Loc  Loc
}

// SkippedList has what the skips with names matched, in input order. Before and After look it up by
// the tokens around it.
type SkippedList struct {
	Items []SkippedText
	// For each, where the token before it ends and the one after it starts
	gaps [][2]int
	// The end of the last token, and how many of the gaps have both ends
	end    int
	closed int
}

func (l *SkippedList) find(side, offset int) []SkippedText {
	lo := sort.Search(len(l.gaps), func(i int) bool { return l.gaps[i][side] >= offset })
	hi := sort.Search(len(l.gaps), func(i int) bool { return l.gaps[i][side] > offset })
	return l.Items[lo:hi]
}

// Before returns what was skipped right before loc, the location of a token or phrase: since the token
// before it.
func (l *SkippedList) Before(loc Loc) []SkippedText { return l.find(1, loc.Start.Offset) }

// After returns what was skipped right after loc, the location of a token or phrase: up to the next
// token.
func (l *SkippedList) After(loc Loc) []SkippedText { return l.find(0, loc.End.Offset) }

func (l *SkippedList) add(kind int, data string, loc Loc) {
	if l == nil {
		return
	}
	text := data[loc.Start.Offset:loc.End.Offset]
	if !utf8.ValidString(text) {
		text = string([]rune(text))
	}
	l.Items = append(l.Items, SkippedText{kind, text, loc})
	l.gaps = append(l.gaps, [2]int{l.end, math.MaxInt})
}

// token is called for each token.
func (l *SkippedList) token(loc Loc) {
	if l == nil {
		return
	}
	for ; l.closed < len(l.gaps); l.closed++ {
		l.gaps[l.closed][1] = loc.Start.Offset
	}
	l.end = loc.End.Offset
}

//@end
//@if contexts
// tyMaxContexts: lexical contexts nested deeper than this are an error.
const tyMaxContexts = 10000

type tyContext struct {
	context int
	pos     Pos
}

// tyContexts are the lexical contexts that were entered, and where.
type tyContexts []tyContext

// step leaves the context, or enters another at a text from pos on. It returns false if there are too
// many.
func (c *tyContexts) step(step int, pos Pos) bool {
	if step > 1 {
		if len(*c) == tyMaxContexts {
			return false
		}
		*c = append(*c, tyContext{step - 2, pos})
	} else if step == 1 && len(*c) > 0 {
		*c = (*c)[:len(*c)-1]
	}
	return true
}

// start is the start state of the innermost context.
func (c tyContexts) start(t *tyLexTables) int {
	if len(c) == 0 {
		return t.start
	}
	return t.starts[c[len(c)-1].context]
}

// unclosed is the error at the end of the input, if it is inside a context with a name.
func (c tyContexts) unclosed(t *tyLexTables, end Pos) *SyntaxError {
	for i := len(c) - 1; i >= 0; i-- {
		if at := c[i]; at.context > 0 {
			msg := tyMsg("end of input inside {0}, which begins at {1}", tyText(t.contexts[at.context]), at.pos.String())
			return tyError(Loc{end, end}, msg, []string{}, "end of input")
		}
	}
	return nil
}

//@end

func tyAdvance(data string, pos Pos, n int) Pos {
	line, col := pos.Line, pos.Col
	end := pos.Offset + n
	for i := pos.Offset; i < end; i++ {
		b := data[i]
		if b == '\n' {
			line++
			col = 1
		} else if b&0xC0 != 0x80 {
			col++
		}
	}
	return Pos{end, line, col}
}

func tyConvert(conv tyConverter, s string, loc Loc, x Externs) (v any, err *SyntaxError) {
	defer func() {
		if r := recover(); r != nil {
			switch e := r.(type) {
			case *tyActionError:
				err = tyError(e.loc, e.message, []string{}, tyPyRepr(s))
			case *ActionError:
				err = tyError(loc, tyText(e.Message), []string{}, tyPyRepr(s))
			default:
				panic(r)
			}
		}
	}()
	return conv(s, loc, x), nil
}

func (t *tyLexTables) step(state int, b byte) int {
	return int(t.trans[state*t.numClasses+int(t.byteClass[b])])
}

// tyFar is what lexing remembers. Matching the longest token may look far ahead for nothing: a comment
// that is never closed is known to be none only at the end of the input. So that the next one does not do
// the same again, what such a scan came through (every tyFarStep bytes, a position and state after which
// no token ended) is remembered, and a scan that comes there stops. So lexing is linear (Reps,
// "Maximal-munch tokenization in linear time").
type tyFar struct {
	states [][]int32 // at each multiple of tyFarStep (nil: nothing yet)
	end    int       // up to where
}

const tyFarStep = 32

// match is the longest match from start on, as in tyLex, using and extending what is remembered.
//@if contexts
func (f *tyFar) match(t *tyLexTables, first int, data string, start int) (length int, acc tyLexAccept) {
	state, i, last := first, start, start
	//@else
//@- func (f *tyFar) match(t *tyLexTables, data string, start int) (length int, acc tyLexAccept) {
	//@- state, i, last := t.start, start, start
	//@end
	lastState := state
scan:
	for i < len(data) {
		state = t.step(state, data[i])
		if state == 0 {
			break
		}
		i++
		if a := t.accept[state]; a != 0 {
			last, lastState, acc = i, state, a
		} else if i%tyFarStep == 0 && i < f.end {
			for _, s := range f.states[i/tyFarStep] {
				if int(s) == state {
					break scan
				}
			}
		}
	}
	if i-last > 2*tyFarStep {
		if f.states == nil {
			f.states = make([][]int32, len(data)/tyFarStep+1)
		}
		state = lastState
		for j := last; j+1 < i; {
			state = t.step(state, data[j])
			j++
			if j%tyFarStep == 0 {
				f.states[j/tyFarStep] = append(f.states[j/tyFarStep], int32(state))
			}
		}
		if f.end < i {
			f.end = i
		}
	}
	return last - start, acc
}

//@if kept
func tyLex(t *tyLexTables, data string, x Externs, skipped *SkippedList) []Token {
	if skipped != nil {
		*skipped = SkippedList{}
	}
	//@else
//@- func tyLex(t *tyLexTables, data string, x Externs) []Token {
	//@end
	//@if contexts
	var contexts tyContexts
	first := t.start
	//@end
	//@if pieces
	// Of the kept skip that is being read: its kind (0: none), where it starts, and how many contexts
	// are around it
	piece, pieceStart, pieceDepth := 0, StartPos, 0
	//@end
	var out []Token
	n := len(data)
	pos := StartPos
	var far tyFar
	for pos.Offset < n {
		start := pos.Offset
		//@if contexts
		state := first
		//@else
		//@- state := t.start
		//@end
		i := start
		lastLen, lastAcc := 0, tyLexAccept(0)
		if start < far.end {
			i = n + 3*tyFarStep // (only far.match scans)
		}
		for i < n {
			state = t.step(state, data[i])
			if state == 0 {
				break
			}
			i++
			if a := t.accept[state]; a != 0 {
				lastLen = i - start
				lastAcc = a
			}
		}
		if i-start-lastLen > 2*tyFarStep {
			//@if contexts
			lastLen, lastAcc = far.match(t, first, data, start)
			//@else
			//@- lastLen, lastAcc = far.match(t, data, start)
			//@end
		}
		if lastLen == 0 {
			// Lexical error: skip one character and hand an error token to the parser
			// (an invalid byte is U+FFFD, of width 1; U+FFFD itself has width 3)
			r, w := utf8.DecodeRuneInString(data[start:])
			end := tyAdvance(data, pos, w)
			loc := Loc{pos, end}
			ch := tyPyRepr(string(r))
			info := tyError(loc, tyMsg("unexpected character {0}", ch), []string{}, ch)
			out = append(out, Token{1, info, loc, data[start:end.Offset]})
			//@if kept
			skipped.token(loc)
			//@end
			pos = end
			continue
		}
		end := tyAdvance(data, pos, lastLen)
		//@if contexts
		kind, conv := int(lastAcc), int(lastAcc)
		if kind >= t.specialFrom {
			a := t.special[kind-t.specialFrom]
			kind, conv = a[0], a[1]
			//@if pieces
			if kind >= t.kinds && a[2] > 1 {
				piece, pieceStart, pieceDepth = kind, pos, len(contexts)
			}
			//@end
			if !contexts.step(a[2], pos) {
				// The rest of the input is not read
				loc := Loc{pos, end}
				msg := tyMsg("lexical contexts are nested too deeply (more than {0})", strconv.Itoa(tyMaxContexts))
				info := tyError(loc, msg, []string{}, tyPyRepr(data[start:end.Offset]))
				out = append(out, Token{1, info, loc, data[start:end.Offset]})
				//@if kept
				skipped.token(loc)
				//@end
				contexts = nil
				pos = tyAdvance(data, end, n-end.Offset)
				break
			}
			first = contexts.start(t)
			//@if pieces
			if piece != 0 {
				if len(contexts) == pieceDepth {
					skipped.add(piece, data, Loc{pieceStart, end})
					piece = 0
				}
				pos = end
				continue
			}
			//@end
		}
		//@if kept
		if kind >= t.kinds {
			skipped.add(kind, data, Loc{pos, end})
			pos = end
			continue
		}
		//@end
		if kind != 1 {
			//@else
		//@- if lastAcc != 1 {
			//@if kept
			if int(lastAcc) >= t.kinds {
				skipped.add(int(lastAcc), data, Loc{pos, end})
				pos = end
				continue
			}
			//@end
			//@end
			lexeme := data[start:end.Offset]
			if !utf8.ValidString(lexeme) {
				// Each invalid byte is U+FFFD, as for lexical errors (strings.ToValidUTF8 makes one of several)
				lexeme = string([]rune(lexeme))
			}
			loc := Loc{pos, end}
			//@if kept
			skipped.token(loc)
			//@end
			var value any
			//@if contexts
			if conv := t.convert[conv]; conv != nil {
				//@else
			//@- if conv := t.convert[int(lastAcc)]; conv != nil {
				//@end
				v, err := tyConvert(conv, lexeme, loc, x)
				if err != nil {
					out = append(out, Token{1, err, loc, lexeme})
					pos = end
					continue
				}
				value = v
			}
			//@if contexts
			out = append(out, Token{kind, value, loc, lexeme})
			//@else
			//@- out = append(out, Token{int(lastAcc), value, loc, lexeme})
			//@end
		}
		pos = end
	}
	//@if contexts
	if err := contexts.unclosed(t, pos); err != nil {
		out = append(out, Token{1, err, err.Loc, ""})
	}
	//@end
	//@if kept
	skipped.token(Loc{pos, pos})
	//@end
	return append(out, Token{0, nil, Loc{pos, pos}, ""})
}

// ---------------- Parsing (checkpoint style) ----------------

//@fx
// tyHost is what actions and guards get: the externs, and the states of the handlers, which operations
// read and change
type tyHost struct {
	Externs
	s tyStates
}

type tyCx = *tyHost

type tyGuardFn func(kind int, v any, loc Loc, x tyCx) bool

//@plain
//- // What actions get
//- type tyCx = Externs
//-
//@end
type tyActionFn func(v []any, l []Loc, loc Loc, x tyCx) any

type tyProd struct {
	lhs int
	n   int
	fn  tyActionFn
	// For the limit of the depth of the values: 1 if the production adds a level, or 0, then the symbols of
	// whose values it is the largest depth. nil: it is that of the symbol if there is only one, else it cannot
	// grow with the input and counts as 0
	nesting []uint16
}

// tyErrInfo is what a syntax error message needs to know about a state (see tySyntaxError).
type tyErrInfo struct {
	expects int    // where the list of the categories it expects starts in cats
	ctx     string // what was just read
	bracket int    // +close / -close for bracket states
	inside  int    // for an opening one, the category in cats of what can come before the closing one
}

type tyParseTables struct {
	// Actions and gotos, rows packed by row displacement: the entry of row b, column c is in cell
	// b + c if the low half of that cell is c. Rows of all configurations are in one array, equal
	// ones once. The high half is the code plus a bias of half its range. Actions: >= 0 shift
	// target, -1 accept, <= -2 reduce (production = -code - 2); a biased code of 0 is the state's
	// most frequent reduction, actDefault[state] (a production), kept out of the row so that more
	// rows are equal.
	actCells   []tyActCell
	gotoCells  []tyGotoCell
	actBase    []tyActBase
	actDefault []tyActDefault
	// The states from this one on only reduce, by actDefault, so the parser does it before it reads
	// the next token
	reducing int
	gotoBase   []tyGotoBase
	prods      []tyProd
	termNames  []string
	// Kernel items of state s, (production, dot): kernels[stateKernel[s]]
	stateKernel []tyStateKernel
	kernels     [][][2]int
	prodLhs     []string
	prodRhs     [][]string
	// Syntax error messages of state s: errors[stateError[s]]
	stateError []tyStateError
	errors     []tyErrInfo
	// Categories: the number of the name in catNames, the number of terminals, the terminals.
	// A list of them: its length, then where each starts in cats
	cats     []tyCat
	catNames []string
	// GLR (empty unless #[glr]): actions besides the one in the table, by (state, terminal);
	// #[prefer] of each production; display name of each nonterminal
	extra   map[[2]int][]int
	prefer  []bool
	ntNames []string
	// Repairs (empty with #[glr]): for each terminal, -1 if a repair never inserts it, -2 if it has no
	// value, -3 if it has one, which a repair with a value cannot make up, else the production
	// computing its value (#[missing]); the nonterminals a repair may insert, with the production
	// computing their value; and #[repair]: whether to try a repair with a value
	repairTerms []int
	repairNts   [][2]int
	repair      bool
	// Whether a rule has the error symbol
	recovers bool
	// For each terminal: 1 an opening bracket, -1 a closing one, 0 none
	brackets []int8
	//@fx
	// How a token is read (readStep): for each terminal with guarded occurrences, its column in the rows,
	// plus 1; the number of columns; for each state and column, where the step starts, or 0; and the steps
	bases []uint16
	width int
	reads []tyReadRow
	steps []tyReadStep
	// Each hidden terminal, which stands for a guarded occurrence, and the terminal of its token
	hidden [][2]int
	guard  tyGuardFn
	//@end
}

func (t *tyParseTables) act(state, term int) (int, bool) {
	i := uint(int(t.actBase[state]) + term)
	if i >= uint(len(t.actCells)) {
		return 0, false
	}
	c := t.actCells[i]
	if int(c&(1<<tyActBits-1)) != term {
		return 0, false
	}
	if c >>= tyActBits; c == 0 {
		return -int(t.actDefault[state]) - 2, true
	}
	return int(c) - 1<<(tyActBits-1), true
}

//@fx
// readStep is what comes first when a token of terminal kind is the lookahead in this state. 0: it is
// plain. Else a place in steps: a 0 and the production of a reduction, or the number of guards to try and
// for each twice its hidden terminal, plus 1 if it must be shown first that the stack can take it.
func (t *tyParseTables) readStep(state, kind int) int {
	if uint(kind) >= uint(len(t.bases)) || t.bases[kind] == 0 {
		return 0
	}
	return int(t.reads[state*t.width+int(t.bases[kind])-1])
}

// base is the terminal of the token that kind stands for.
func (t *tyParseTables) base(kind int) int {
	for _, x := range t.hidden {
		if x[0] == kind {
			return x[1]
		}
	}
	return kind
}

// readings are the terminals that a token may be read as: its own, then the hidden ones.
func (t *tyParseTables) readings(kind int) []int {
	out := []int{kind}
	for _, x := range t.hidden {
		if x[1] == kind {
			out = append(out, x[0])
		}
	}
	return out
}

//@end
// check returns the token, or an ERROR token if its kind is not one of the grammar (a lexer of the
// user's own can make one): the tables have no entries for it.
func (t *tyParseTables) check(tok *Token) *Token {
	if uint(tok.Kind) >= uint(len(t.termNames)) {
		return tyUnknown(tok)
	}
	return tok
}

func tyUnknown(tok *Token) *Token {
	e := tyError(tok.Loc, tyMsg("unknown token kind {0}", strconv.Itoa(tok.Kind)), []string{}, tyPyRepr(tok.Text))
	return &Token{1, e, tok.Loc, tok.Text}
}

func (t *tyParseTables) gotoOk(state, nt int) (int, bool) {
	c := t.gotoCells[int(t.gotoBase[state])+nt]
	return int(c>>tyGotoBits) - 1<<(tyGotoBits-1), int(c&(1<<tyGotoBits-1)) == nt
}

func (t *tyParseTables) gotoOf(state, nt int) int {
	to, ok := t.gotoOk(state, nt)
	if !ok {
		panic("polypact: missing goto")
	}
	return to
}

func (t *tyParseTables) items(state int) [][2]int { return t.kernels[t.stateKernel[state]] }

func (t *tyParseTables) errInfo(state int) *tyErrInfo { return &t.errors[t.stateError[state]] }

// symbol is the symbol a state is entered on ("" for a start state).
func (t *tyParseTables) symbol(state int) string {
	if it := t.items(state); len(it) > 0 && it[0][1] > 0 {
		return t.prodRhs[it[0][0]][it[0][1]-1]
	}
	return ""
}

type tyFrame struct {
	state int
	value any
	loc   Loc
	below *tyFrame
	// There is no value: the phrase has a token made up to find more errors, or its action failed
	void bool
	// How deep the value is nested, if that is known to matter
	depth int
	//@fx
	// The states of the handlers after the step that made the frame
	states tyStates
	//@end
}

// push is the parser with one more frame on below, a part of its stack.
func (e *Env) push(state int, value any, loc Loc, below *tyFrame, void bool) *Env {
	c := *e
	c.top = &tyFrame{state: state, value: value, loc: loc, below: below, void: void}
	//@fx
	c.top.states = e.states
	//@end
	return &c
}

// How deep a value may be nested, unless the caller says so. Code that follows a value takes stack for each
// level.
const tyMaxDepth = 1000

func tyNestedTooDeep(max int, loc Loc) *tyActionError {
	return &tyActionError{tyMsg("nested too deeply: more than {0} levels", strconv.Itoa(max)), loc}
}

// Number of tokens that must be shifted after an error before a new error is reported (as in yacc).
const tyErrShifts = 3

// How many errors a parse finds before it stops, unless the caller says so.
const tyMaxErrors = 100

type tyErrList struct {
	info *SyntaxError
	rest *tyErrList
	// How many there are, with this one
	count int
}

func (e *tyErrList) add(info *SyntaxError) *tyErrList { return &tyErrList{info, e, e.len() + 1} }

func (e *tyErrList) len() int {
	if e == nil {
		return 0
	}
	return e.count
}

func (e *tyErrList) list() []*SyntaxError {
	out := []*SyntaxError{}
	for ; e != nil; e = e.rest {
		out = append(out, e.info)
	}
	for i, j := 0, len(out)-1; i < j; i, j = i+1, j-1 {
		out[i], out[j] = out[j], out[i]
	}
	return out
}

// StackElement is one stack entry: the LR state, the grammar symbol it was entered on, its value and location.
type StackElement struct {
	State  int
	Symbol string
	Value  any
	Loc    Loc
}

// LrItem is an LR(0) item: production number and dot position.
type LrItem struct {
	Production int
	Dot        int
	Lhs        string
	Rhs        []string
}

func (it LrItem) String() string {
	parts := append([]string{}, it.Rhs[:it.Dot]...)
	parts = append(parts, ".")
	parts = append(parts, it.Rhs[it.Dot:]...)
	return it.Lhs + " -> " + strings.Join(parts, " ")
}

// Env is the parser state. It is immutable, so a saved Env can be resumed at any time.
type Env struct {
	tables    *tyParseTables
	top       *tyFrame
	lookahead *Token
	externs   Externs
	maxDepth  int
	errShifts int
	// The brackets opened in the tokens that recovery dropped since the error symbol was shifted
	nest   int
	errors *tyErrList
	//@fx
	// The states of the handlers
	states tyStates
	// The terminal as which the lookahead is read, plus 1 (0: that is not decided yet)
	read int
	// The parser before the first reduction that it made only because guarded readings of the lookahead
	// make it: if the token turns out to be plain, the error is about this state
	before *Env
	//@end
}

//@fx
// States are the states of the handlers.
func (e *Env) States() tyStates { return e.states }

// unread is the parser with top as its stack and the states of that frame, and nothing decided about the
// lookahead: what has been dropped from the stack has no effects.
func (e *Env) unread(top *tyFrame) *Env {
	c := *e
	c.top, c.states, c.read, c.before = top, top.states, 0, nil
	return &c
}

//@plain
//- func (e *Env) unread(top *tyFrame) *Env {
//- 	c := *e
//- 	c.top = top
//- 	return &c
//- }
//-
//@end
func (e *Env) with() *Env { c := *e; return &c }

// State is the current LR state.
func (e *Env) State() int { return e.top.state }

// Lookahead is the token being decided on, or nil.
func (e *Env) Lookahead() *Token { return e.lookahead }

// Errors are the errors reported so far, in input order.
func (e *Env) Errors() []*SyntaxError { return e.errors.list() }

// ExpectedTokens are the names of the terminals that are Acceptable now (excluding error).
func (e *Env) ExpectedTokens() []string {
	//@fx
	return tyNamesOf(e.tables, tyNamed(e.tables, tyExpected(e)))
	//@plain
	//- return tyNamesOf(e.tables, tyExpected(e))
	//@end
}

// Acceptable reports whether feeding terminal kind next leads to at least one shift (or accept). It
// is true also if that is not known after 1000 reductions.
//@fx
// Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits.
func (e *Env) Acceptable(kind int) bool {
	if uint(kind) >= uint(len(e.tables.termNames)) {
		return false
	}
	for _, k := range e.tables.readings(kind) {
		if tyFeed(e.tables, e.top, k) != nil {
			return true
		}
	}
	return false
}
//@plain
//- func (e *Env) Acceptable(kind int) bool {
//- 	return uint(kind) < uint(len(e.tables.termNames)) && tyFeed(e.tables, e.top, kind) != nil
//- }
//@end

// The reductions one terminal may cause when it is only tried. With more, it counts as taken: an
// error must not cost a walk down a stack as deep as the input is long for each terminal.
const tyTrialSteps = 1000

// tyFeed runs the reductions terminal kind causes, at most tyTrialSteps, and shifts it, on states only (no values).
// It returns nil if kind is an error there. Accepting returns the frame unchanged.
func tyFeed(t *tyParseTables, top *tyFrame, kind int) *tyFrame {
	return tyFeedIn(t, top, kind, tyTrialSteps)
}

func tyFeedIn(t *tyParseTables, top *tyFrame, kind int, most int) *tyFrame {
	for steps := 0; ; steps++ {
		code, ok := t.act(top.state, kind)
		if !ok {
			return nil
		}
		if code == -1 {
			return top
		}
		if code >= 0 {
			return &tyFrame{state: code, loc: top.loc, below: top}
		}
		if steps == most {
			return top
		}
		p := t.prods[-code-2]
		f := top
		for i := 0; i < p.n; i++ {
			f = f.below
		}
		top = &tyFrame{state: t.gotoOf(f.state, p.lhs), loc: f.loc, below: f}
	}
}

// Top is the top of the stack, or nil if the stack holds only the start state.
func (e *Env) Top() *StackElement {
	f := e.top
	if f.below == nil {
		return nil
	}
	return &StackElement{f.state, e.tables.symbol(f.state), f.value, f.loc}
}

// Pop is this state with the top stack entry removed, or nil if the stack holds only the start state.
func (e *Env) Pop() *Env {
	if e.top.below == nil {
		return nil
	}
	return e.unread(e.top.below)
}

// Stack lists the stack entries from bottom to top (the start state is not included).
func (e *Env) Stack() []StackElement {
	var out []StackElement
	for f := e.top; f.below != nil; f = f.below {
		out = append(out, StackElement{f.state, e.tables.symbol(f.state), f.value, f.loc})
	}
	for i, j := 0, len(out)-1; i < j; i, j = i+1, j-1 {
		out[i], out[j] = out[j], out[i]
	}
	return out
}

// Items are the kernel LR(0) items of a state; a negative state means the current one.
func (e *Env) Items(state int) []LrItem {
	if state < 0 {
		state = e.top.state
	}
	t := e.tables
	var out []LrItem
	for _, pd := range t.items(state) {
		out = append(out, LrItem{pd[0], pd[1], t.prodLhs[pd[0]], t.prodRhs[pd[0]]})
	}
	return out
}

// Production is a production as a completed item (the dot at the end), e.g. that of AboutToReduce.
func (e *Env) Production(p int) LrItem {
	t := e.tables
	return LrItem{p, len(t.prodRhs[p]), t.prodLhs[p], t.prodRhs[p]}
}

// Checkpoint is one step of the parser: *InputNeeded, *Shifting, *AboutToReduce, *HandlingError, *Accepted or *Rejected.
type Checkpoint interface{ isCheckpoint() }

// InputNeeded: the parser needs the next token (see Offer).
type InputNeeded struct{ Env *Env }

// Shifting: a token (or the error symbol) is about to be shifted.
type Shifting struct{ Before, After *Env }

// AboutToReduce: a production is about to be reduced.
type AboutToReduce struct {
	Env        *Env
	Production int
}

// HandlingError: an error was detected. Resume performs yacc-style recovery.
// Error is the error that this step reports, or nil when the report is suppressed
// (fewer than 3 tokens shifted since the previous error) or was already made by the lexer.
type HandlingError struct {
	Env   *Env
	Error *SyntaxError
	// value of the error symbol to shift
	info *SyntaxError
	// number of stack entries to drop first (the right-hand side of a failed action)
	pop int
	// The production whose action failed (-1: none did)
	reduce int
	// the lookahead is a lexer error token: consume it rather than keep it
	consume bool
}

// Accepted: the input was accepted.
type Accepted struct {
	Value  any
	Errors []*SyntaxError
	//@fx
	// The states of the handlers at the end
	States tyStates
	//@end
}

// Rejected: recovery failed. Error is the first reported error.
type Rejected struct {
	Error  *SyntaxError
	Errors []*SyntaxError
}

func (*InputNeeded) isCheckpoint()   {}
func (*Shifting) isCheckpoint()      {}
func (*AboutToReduce) isCheckpoint() {}
func (*HandlingError) isCheckpoint() {}
func (*Accepted) isCheckpoint()      {}
func (*Rejected) isCheckpoint()      {}

// WithMaxDepth is this parser with another limit of how deep values may be nested, as ParseOptions.MaxDepth.
func (c *InputNeeded) WithMaxDepth(maxDepth int) *InputNeeded {
	env := c.Env.with()
	env.maxDepth = maxDepth
	if maxDepth <= 0 {
		env.maxDepth = tyMaxDepth
	}
	return &InputNeeded{env}
}

// Offer feeds the next token.
func (c *InputNeeded) Offer(tok Token) Checkpoint {
	return tyOffer(c.Env, c.Env.tables.check(&tok))
}

func tyOffer(env *Env, tok *Token) Checkpoint {
	e := env.with()
	if tok.Kind == 1 {
		// An error token from the lexer has already been diagnosed: record it as is
		e.errors = e.errors.add(tyTokenError(tok))
	}
	e.lookahead = tok
	//@fx
	e.read, e.before = 0, nil
	//@end
	return tyDecide(e)
}

//@fx
// tyOfferPlain offers a token that a repair makes up: it is plain, whatever its guards say.
func tyOfferPlain(env *Env, tok *Token) Checkpoint {
	e := env.with()
	e.lookahead, e.read, e.before = tok, tok.Kind+1, nil
	return tyDecide(e)
}

// tyRead decides how to read the lookahead: by the first guard that is true, or plainly. It returns the
// parser after that and the terminal, or a checkpoint if something else comes first: a reduction, which the
// token causes whichever way it is read, or the error of a guard.
func tyRead(env *Env) (*Env, int, Checkpoint) {
	la, t := env.lookahead, env.tables
	if env.read > 0 {
		return env, env.read - 1, nil
	}
	at := t.readStep(env.top.state, la.Kind)
	e := env.with()
	read := la.Kind
	if at > 0 {
		n := int(t.steps[at])
		if n == 0 {
			if _, ok := t.act(env.top.state, la.Kind); !ok && env.before == nil {
				e.before = env
			}
			return nil, 0, &AboutToReduce{e, int(t.steps[at+1])}
		}
		x := &tyHost{env.externs, env.states}
		for _, y := range t.steps[at+1 : at+1+n] {
			k := int(y / 2)
			if y%2 == 1 && tyFeedIn(t, env.top, k, -1) == nil {
				continue
			}
			holds, info := tyAsk(t, k, la, x)
			if info != nil {
				return nil, 0, &HandlingError{env, info, info, 0, -1, false}
			}
			if holds {
				read = k
				break
			}
		}
		e.states = x.s
	}
	e.read = read + 1
	return e, read, nil
}

// tyAsk evaluates a guard, and turns its error into a SyntaxError.
func tyAsk(t *tyParseTables, kind int, la *Token, x tyCx) (holds bool, info *SyntaxError) {
	defer func() {
		if r := recover(); r != nil {
			info = tyErrorOf(r, la.Loc)
		}
	}()
	return t.guard(kind, la.Value, la.Loc, x), nil
}

// tyNamed are the terminals of kinds that a message or a list of expected tokens names: a hidden one adds
// nothing where its token is expected too, and several may have the same name.
func tyNamed(t *tyParseTables, kinds []int) []int {
	var named []int
search:
	for _, k := range kinds {
		if b := t.base(k); b != k && tyHas(kinds, b) {
			continue
		}
		for _, x := range named {
			if t.termNames[x] == t.termNames[k] {
				continue search
			}
		}
		named = append(named, k)
	}
	return named
}

//@end
// tyErrorOf is the error that an action raised, at loc if it does not say where: r is what it panicked
// with. Anything else goes on.
func tyErrorOf(r any, loc Loc) *SyntaxError {
	switch e := r.(type) {
	case *tyActionError:
		return tyError(e.loc, e.message, []string{}, "")
	case *ActionError:
		return tyError(loc, tyText(e.Message), []string{}, "")
	}
	panic(r)
}

// Resume continues after the shift.
func (c *Shifting) Resume() Checkpoint { return tyDecide(c.After) }

// Resume performs the reduction.
func (c *AboutToReduce) Resume() (cp Checkpoint) {
	defer func() {
		if r := recover(); r != nil {
			info := tyErrorOf(r, tyRhsLoc(c.Env, c.Production))
			cp = &HandlingError{c.Env, info, info, c.Env.tables.prods[c.Production].n, c.Production, false}
		}
	}()
	return tyDecide(tyReduce(c.Env, c.Production))
}

// Resume performs one round of error recovery.
func (c *HandlingError) Resume() Checkpoint {
	if env := tyLeave(c); env != nil {
		return tyDecide(env)
	}
	return tyRecover(c)
}

func tyStart(t *tyParseTables, state int, x tyCx) *InputNeeded {
	//@fx
	return &InputNeeded{&Env{tables: t, top: &tyFrame{state: state, loc: NoLoc, states: x.s}, externs: x.Externs, maxDepth: tyMaxDepth, states: x.s}}
	//@plain
	//- return &InputNeeded{&Env{tables: t, top: &tyFrame{state: state, loc: NoLoc}, externs: x, maxDepth: tyMaxDepth}}
	//@end
}

func tyTokenError(tok *Token) *SyntaxError {
	if e, ok := tok.Value.(*SyntaxError); ok {
		return e
	}
	return tyError(tok.Loc, tyText("invalid token"), []string{}, tyPyRepr(tok.Text))
}

func tyDecide(env *Env) Checkpoint {
	la := env.lookahead
	t := env.tables
	// Right after a recovery the token is read first: if the action fails, that token is discarded, so
	// recovery comes to an end
	if s := env.top.state; s >= t.reducing && (la != nil || env.errShifts < tyErrShifts) {
		return &AboutToReduce{env, int(t.actDefault[s])}
	}
	if la == nil {
		return &InputNeeded{env}
	}
	//@fx
	env, kind, cp := tyRead(env)
	if cp != nil {
		return cp
	}
	//@plain
	//- kind := la.Kind
	//@end
	code, ok := t.act(env.top.state, kind)
	if !ok {
		if la.Kind == 1 {
			return &HandlingError{env, nil, tyTokenError(la), 0, -1, true}
		}
		info := tySyntaxError(env)
		if env.errShifts == 0 {
			return &HandlingError{env, info, info, 0, -1, false}
		}
		// Suppressed: the error symbol keeps carrying the most recently reported error
		last := info
		if env.errors != nil {
			last = env.errors.info
		}
		return &HandlingError{env, nil, last, 0, -1, false}
	}
	if code >= 0 {
		var value any
		n := env.errShifts
		if la.Kind == 1 {
			value = tyTokenError(la)
			n = tyErrShifts
		} else {
			value = la.Value
			if n > 0 {
				n--
			}
		}
		after := env.push(code, value, la.Loc, env.top, false)
		after.lookahead = nil
		after.errShifts = n
		return &Shifting{env, after}
	}
	if code == -1 {
		//@fx
		return &Accepted{env.top.value, env.Errors(), env.states}
		//@plain
		//- return &Accepted{env.top.value, env.Errors()}
		//@end
	}
	return &AboutToReduce{env, -code - 2}
}

func (t *tyParseTables) onlyReduction(state int) int {
	prod := -1
	for k := range t.termNames {
		code, ok := t.act(state, k)
		if !ok {
			continue
		}
		if code > -2 || (prod >= 0 && -code-2 != prod) {
			return -1
		}
		prod = -code - 2
	}
	return prod
}

// inCategory tells whether terminal kind is in the category that starts at at in cats.
func (t *tyParseTables) inCategory(at, kind int) bool {
	for _, k := range t.cats[at+2 : at+2+int(t.cats[at+1])] {
		if int(k) == kind {
			return true
		}
	}
	return false
}

// tyLeave: recovery drops tokens until one fits, but not past the end of what has the error:
//   - if the token closes the brackets around it, what has the error goes, and the parser continues inside
//     the brackets without it;
//   - if the token cannot be in these brackets, they were not closed, and the parser continues where it takes
//     the token outside of them, after an error symbol in place of what has the brackets if it takes one there.
//
// nil if this is not so.
func tyLeave(h *HandlingError) *Env {
	e := h.Env
	t := e.tables
	if e.lookahead == nil || h.consume || h.pop > 0 || h.Error != nil || e.errShifts != tyErrShifts || e.nest > 0 {
		return nil
	}
	kind := e.lookahead.Kind
	closes := t.brackets[kind] == -1
	if !closes && !t.recovers {
		return nil
	}
	budget := tyTrialSteps
	var closed []int
	// Whether the parser is outside of the brackets around the error
	left := false
	loc := e.top.loc
	for top := e.top.below; top != nil && budget > 0; top = top.below {
		budget--
		if closes {
			if st, _ := tyRepairStep(t, top, kind, &budget); st != 2 {
				return e.unread(top)
			}
		}
		if closes || left {
			if code, ok := t.act(top.state, 1); ok && code >= 0 {
				if st, _ := tyRepairStep(t, &tyFrame{state: code, loc: top.loc, below: top}, kind, &budget); st != 2 {
					return e.unread(top).push(code, h.info, loc, top, false)
				}
			}
		}
		info := t.errInfo(top.state)
		b := info.bracket
		n := len(closed) - 1
		if b < 0 {
			closed = append(closed, -b)
		} else if b > 0 && n >= 0 && closed[n] == b {
			closed = closed[:n]
		} else if b > 0 {
			if n >= 0 || !t.recovers || b == kind || t.inCategory(info.inside, kind) {
				return nil
			}
			left = true
		}
		if top.loc.Start.Offset < loc.Start.Offset {
			loc.Start = top.loc.Start
		}
		if top.loc.End.Offset > loc.End.Offset {
			loc.End = top.loc.End
		}
	}
	return nil
}

// tyRecover is one round of recovery. Without a state that can shift error the input is rejected.
func tyRecover(h *HandlingError) Checkpoint {
	s, errors := tyTryRecover(h)
	if s != nil {
		return s
	}
	errs := errors.list()
	first := h.info
	if len(errs) > 0 {
		first = errs[0]
	}
	return &Rejected{first, errs}
}

// tyTryRecover is yacc-style recovery: pop to a state that can shift error, then shift it. If there is
// none, it returns nil and the errors.
// See the Python runtime for the exact rules; both must behave identically.
func tyTryRecover(h *HandlingError) (*Shifting, *tyErrList) {
	e := h.Env
	t := e.tables
	errors := e.errors
	if h.Error != nil {
		errors = errors.add(h.Error)
	}
	var lo, hi *Pos
	cover := func(l Loc) {
		if lo == nil || l.Start.Offset < lo.Offset {
			s := l.Start
			lo = &s
		}
		if hi == nil || l.End.Offset > hi.Offset {
			x := l.End
			hi = &x
		}
	}
	top := e.top
	for i := 0; i < h.pop; i++ {
		cover(top.loc)
		top = top.below
	}
	la := e.lookahead
	nest := 0
	if la != nil {
		cover(la.Loc)
		if h.consume {
			la = nil
		} else if e.errShifts == tyErrShifts {
			// Recovery just happened and this token still does not fit: discard it
			if la.Kind == 0 {
				return nil, errors
			}
			switch nest = e.nest; t.brackets[la.Kind] {
			case 1:
				nest++
			case -1:
				nest = max(nest-1, 0)
			}
			la = nil
		}
	}
	popped := false
	var code int
	for {
		if c, ok := t.act(top.state, 1); ok && c >= 0 {
			code = c
			break
		}
		red := -1
		if !popped {
			red = t.onlyReduction(top.state)
		}
		if red >= 0 {
			// Default reduction: the state can only reduce, so finish that phrase instead of discarding it
			if next, info := tyTryReduce(e.unread(top), red); info == nil {
				top = next.top
			} else {
				errors = errors.add(info)
				for i := 0; i < t.prods[red].n; i++ {
					cover(top.loc)
					top = top.below
				}
				popped = true
			}
			continue
		}
		if top.below == nil {
			return nil, errors
		}
		cover(top.loc)
		top = top.below
		popped = true
	}
	if lo == nil {
		l, h := top.loc.End, top.loc.End
		lo, hi = &l, &h
	}
	after := e.unread(top).push(code, h.info, Loc{*lo, *hi}, top, false)
	after.lookahead, after.errShifts, after.nest, after.errors = la, tyErrShifts, nest, errors
	return &Shifting{e, after}, nil
}

func tyTryReduce(env *Env, prod int) (next *Env, info *SyntaxError) {
	defer func() {
		if r := recover(); r != nil {
			info = tyErrorOf(r, tyRhsLoc(env, prod))
		}
	}()
	return tyReduce(env, prod), nil
}

func tyRhsLoc(env *Env, prod int) Loc {
	f := env.top
	loc := Loc{f.loc.End, f.loc.End}
	for i := env.tables.prods[prod].n; i > 0; i-- {
		if f.loc.Start != f.loc.End {
			loc.Start = f.loc.Start
		}
		f = f.below
	}
	return loc
}

func tyReduce(env *Env, prod int) *Env {
	t := env.tables
	p := t.prods[prod]
	vals := make([]any, p.n)
	locs := make([]Loc, p.n)
	depths := make([]int, p.n)
	f := env.top
	void := false
	for i := p.n - 1; i >= 0; i-- {
		vals[i] = f.value
		locs[i] = f.loc
		depths[i] = f.depth
		void = void || f.void
		f = f.below
	}
	var loc Loc
	if p.n > 0 {
		loc = tyCovered(locs)
	} else {
		loc = Loc{f.loc.End, f.loc.End}
	}
	// The action does not run without the values
	var value any
	depth := 0
	if !void {
		if len(p.nesting) > 0 {
			for _, k := range p.nesting[1:] {
				depth = max(depth, depths[k])
			}
			depth += int(p.nesting[0])
		} else if p.n == 1 {
			depth = depths[0]
		}
		if depth > env.maxDepth {
			panic(tyNestedTooDeep(env.maxDepth, loc))
		}
		//@fx
		x := &tyHost{env.externs, env.states}
		value = p.fn(vals, locs, loc, x)
		env = env.with()
		env.states = x.s
		//@plain
		//- value = p.fn(vals, locs, loc, env.externs)
		//@end
	}
	c := env.push(t.gotoOf(f.state, p.lhs), value, loc, f, void)
	c.top.depth = depth
	return c
}

// tyReduceVoid is the parser after a reduction whose action failed: it goes on without the value.
func tyReduceVoid(h *HandlingError) *Env {
	c := h.Env.with()
	//@fx
	c.states = c.top.states
	//@end
	loc := tyRhsLoc(c, h.reduce)
	p := c.tables.prods[h.reduce]
	f := c.top
	for i := 0; i < p.n; i++ {
		f = f.below
	}
	c = c.push(c.tables.gotoOf(f.state, p.lhs), nil, loc, f, true)
	if h.Error != nil {
		c.errors = c.errors.add(h.Error)
	}
	return c
}

// tyExpected lists the terminals of the state's row that the parser would take with this stack, but
// for error: a lookahead of a reduction may be an error after it, since a state serves several
// contexts.
func tyExpected(env *Env) []int {
	var kinds []int
	for k := range env.tables.termNames {
		if k != 1 && tyFeed(env.tables, env.top, k) != nil {
			kinds = append(kinds, k)
		}
	}
	return kinds
}

func tyNamesOf(t *tyParseTables, kinds []int) []string {
	names := make([]string, len(kinds))
	for i, k := range kinds {
		names[i] = t.termNames[k]
	}
	return names
}

func tyHas(kinds []int, k int) bool {
	for _, x := range kinds {
		if x == k {
			return true
		}
	}
	return false
}

// With more alternatives than this, a message does not name what is expected
const tyMaxAlternatives = 8

// tyDescribe is what a message says that the states at expect, whose terminals are kinds ("": nothing),
// and whether that is a single category. A category stands for its terminals only if all of them are in
// kinds; the others are named if they are in named.
func tyDescribe(t *tyParseTables, at []int, kinds, named []int) (string, bool) {
	var names []string
	covered := map[int]bool{}
	var list []tyCat
	for _, s := range at {
		i := t.errInfo(s).expects
		list = append(list, t.cats[i+1:i+1+int(t.cats[i])]...)
	}
	for _, i := range list {
		c := int(i)
		terms := t.cats[c+2 : c+2+int(t.cats[c+1])]
		all, more := true, false
		for _, k := range terms {
			all = all && tyHas(kinds, int(k))
			more = more || !covered[int(k)]
		}
		if !all || !more {
			continue
		}
		for _, k := range terms {
			covered[int(k)] = true
		}
		name, dup := t.catNames[t.cats[c]], false
		for _, x := range names {
			dup = dup || x == name
		}
		if !dup {
			names = append(names, name)
		}
	}
	cats := len(names)
	for _, k := range named {
		if !covered[k] {
			names = append(names, t.termNames[k])
		}
	}
	n := len(names)
	if n == 0 || n > tyMaxAlternatives {
		return "", false
	}
	desc := tyText(names[0])
	for i, name := range names[1:] {
		if i+2 < n {
			desc = tyMsg("{0}, {1}", desc, tyText(name))
		} else {
			desc = tyMsg("{0} or {1}", desc, tyText(name))
		}
	}
	return desc, n == 1 && cats == 1
}

// tyUnexpected is the message about a token where desc ("": too much to say) is expected after ctx.
func tyUnexpected(desc, ctx, found string) string {
	ctx = tyQuote(ctx)
	switch {
	case desc == "" && ctx == "":
		return tyMsg("unexpected {0}", found)
	case desc == "":
		return tyMsg("unexpected {0} after {1}", found, ctx)
	case ctx == "":
		return tyMsg("expected {0}, found {1}", desc, found)
	}
	return tyMsg("expected {0} after {1}, found {2}", desc, ctx, found)
}

func tySyntaxError(env *Env) *SyntaxError {
	//@fx
	if env.before != nil {
		env = env.before
	}
	//@end
	la := env.lookahead
	t := env.tables
	s := env.top.state
	found := "end of input"
	if la.Kind != 0 {
		found = t.termNames[la.Kind]
	}
	kinds := tyExpected(env)
	info := t.errInfo(s)
	named := kinds
	//@fx
	named = tyNamed(t, kinds)
	//@end
	desc, single := tyDescribe(t, []int{s}, kinds, named)
	// Tokens whose insertion would let the parser take the lookahead
	var fits []int
	for _, k := range kinds {
		if k > 1 && tyFeed(t, tyFeed(t, env.top, k), la.Kind) != nil {
			fits = append(fits, k)
		}
	}
	var msg string
	switch {
	case single || len(fits) != 1:
		msg = tyUnexpected(desc, info.ctx, tyText(found))
	case la.Kind == 0:
		msg = tyMsg("expected {0} at end of input", tyText(t.termNames[fits[0]]))
	default:
		msg = tyMsg("expected {0} before {1}", tyText(t.termNames[fits[0]]), tyText(found))
	}
	// The innermost unclosed bracket, if inserting its closing bracket would fix the error
	var pending []int
	for fr := env.top; fr.below != nil; fr = fr.below {
		b := t.errInfo(fr.state).bracket
		if b < 0 {
			pending = append(pending, -b)
		} else if b > 0 {
			if len(pending) > 0 {
				c := pending[len(pending)-1]
				pending = pending[:len(pending)-1]
				if c != b {
					break
				}
				continue
			}
			for _, k := range fits {
				if k == b {
					msg = tyMsg("{0}; {1} at {2} has no matching {3}", msg, tyText(t.symbol(fr.state)), fr.loc.Start.String(), tyText(t.termNames[b]))
				}
			}
			break
		}
	}
	return tyError(la.Loc, msg, tyNamesOf(t, named), found)
}

//@fx
// tyShiftable tells whether the parser can shift a terminal after the reductions that it causes, on the
// states of the stack.
func tyShiftable(t *tyParseTables, states []tySlot, kind int) bool {
	// The stack is states, then more
	var more []int
	for {
		state := states[len(states)-1].state
		if len(more) > 0 {
			state = more[len(more)-1]
		}
		code, ok := t.act(state, kind)
		if !ok || code >= -1 {
			return ok
		}
		p := t.prods[-code-2]
		above := min(p.n, len(more))
		more = more[:len(more)-above]
		states = states[:len(states)-(p.n-above)]
		state = states[len(states)-1].state
		if len(more) > 0 {
			state = more[len(more)-1]
		}
		more = append(more, t.gotoOf(state, p.lhs))
	}
}

// tyFast is the parsing loop without checkpoints: the stack is held in slices and no
// intermediate states are built. It returns the value on acceptance, and false at the first error.
func tyFast(t *tyParseTables, state int, tokens []Token, i *int, maxDepth int, x tyCx) (any, bool) {
	// The terminal as which the token is read, and whether that is decided
	var kind int
	var decided bool
//@plain
//- // tyFast is the parsing loop without checkpoints: the stack is held in slices and no
//- // intermediate states are built. It returns the value on acceptance. At the first error it
//- // returns the checkpoint the checkpoint API would have reached there, and a lexer error token
//- // still to be offered to it (then the checkpoint is InputNeeded). i counts the tokens read.
//- func tyFast(t *tyParseTables, state int, tokens []Token, i *int, maxDepth int, x tyCx) (any, Checkpoint, *Token) {
//@end
	states := make([]tySlot, 1, 256)
	values := make([]any, 1, 256)
	locs := make([]Loc, 1, 256)
	states[0] = tySlot{state, 0}
	locs[0] = NoLoc
	reducing := t.reducing
	// The next token, once it is read
	var tok *Token
	for {
		var prod int
		if state >= reducing {
			prod = int(t.actDefault[state])
		} else {
			if tok == nil {
				tok = t.check(&tokens[*i])
				*i++
				if tok.Kind == 1 {
					//@fx
					return nil, false
					//@plain
					//- return nil, &InputNeeded{tyEnvOf(t, states, values, locs, nil, maxDepth, x)}, tok
					//@end
				}
				//@fx
				kind, decided = tok.Kind, false
				//@end
			}
			//@fx
			if !decided {
				if at := t.readStep(state, kind); at > 0 {
					n := int(t.steps[at])
					if n == 0 {
						prod = int(t.steps[at+1])
						goto reduce
					}
					for _, y := range t.steps[at+1 : at+1+n] {
						if y%2 == 1 && !tyShiftable(t, states, int(y/2)) {
							continue
						}
						holds, info := tyAsk(t, int(y/2), tok, x)
						if info != nil {
							return nil, false
						}
						if holds {
							kind = int(y / 2)
							break
						}
					}
				}
				decided = true
			}
			if code, ok := t.act(state, kind); !ok {
				return nil, false
			//@plain
			//- if code, ok := t.act(state, tok.Kind); !ok {
			//- 	return nil, tyDecide(tyEnvOf(t, states, values, locs, tok, maxDepth, x)), nil
			//@end
			} else if code >= 0 {
				state = code
				states = append(states, tySlot{state, 0})
				values = append(values, tok.Value)
				locs = append(locs, tok.Loc)
				tok = nil
				continue
			} else if code == -1 {
				//@fx
				return values[len(values)-1], true
				//@plain
				//- return values[len(values)-1], nil, nil
				//@end
			} else {
				prod = -code - 2
			}
		}
		//@fx
	reduce:
		//@end
		p := &t.prods[prod]
		base := len(values) - p.n
		var loc Loc
		if p.n > 0 {
			loc = tyCovered(locs[base:])
		} else {
			loc = Loc{locs[base-1].End, locs[base-1].End}
		}
		depth := 0
		if len(p.nesting) > 0 {
			for _, k := range p.nesting[1:] {
				depth = max(depth, states[base+int(k)].depth)
			}
			depth += int(p.nesting[0])
		} else if p.n == 1 {
			depth = states[base].depth
		}
		value, info := tyCall(p.fn, values[base:], locs[base:], loc, depth, maxDepth, x)
		if info != nil {
			//@fx
			return nil, false
			//@plain
			//- env := tyEnvOf(t, states, values, locs, tok, maxDepth, x)
			//- return nil, &HandlingError{env, info, info, p.n, prod, false}, nil
			//@end
		}
		for k := base; k < len(values); k++ {
			values[k] = nil
		}
		states = states[:base]
		values = values[:base]
		locs = locs[:base]
		state = t.gotoOf(states[base-1].state, p.lhs)
		states = append(states, tySlot{state, depth})
		values = append(values, value)
		locs = append(locs, loc)
	}
}

// tySlot is a state on the stack of the loop, and how deep the value there is nested.
type tySlot struct{ state, depth int }

// tyCall runs a semantic action, whose value is nested as deep as depth, and turns its error into a SyntaxError.
func tyCall(fn tyActionFn, v []any, l []Loc, loc Loc, depth, maxDepth int, x tyCx) (value any, info *SyntaxError) {
	if depth > maxDepth {
		return nil, tyErrorOf(tyNestedTooDeep(maxDepth, loc), loc)
	}
	defer func() {
		if r := recover(); r != nil {
			info = tyErrorOf(r, loc)
		}
	}()
	return fn(v, l, loc, x), nil
}

//@plain
//- // tyEnvOf builds the persistent Env of a stack held in slices.
//- func tyEnvOf(t *tyParseTables, states []tySlot, values []any, locs []Loc, la *Token, maxDepth int, x tyCx) *Env {
//- 	var top *tyFrame
//- 	for k := range states {
//- 		top = &tyFrame{state: states[k].state, depth: states[k].depth, value: values[k], loc: locs[k], below: top}
//- 	}
//- 	if la != nil {
//- 		// Not the caller's token
//- 		tok := *la
//- 		la = &tok
//- 	}
//- 	return &Env{tables: t, top: top, lookahead: la, externs: x, maxDepth: maxDepth}
//- }
//-
//@end
// tyFull returns the errors, if there are as many as the caller wants, else nil.
func tyFull(cp Checkpoint, max int) []*SyntaxError {
	var env *Env
	var last *SyntaxError
	switch c := cp.(type) {
	case *InputNeeded:
		env = c.Env
	case *AboutToReduce:
		env = c.Env
	case *Shifting:
		env = c.After
	case *HandlingError:
		env, last = c.Env, c.Error
	default:
		return nil
	}
	errors := env.errors
	if n := errors.len(); n < max-1 || n < max && last == nil {
		return nil
	}
	if last != nil {
		errors = errors.add(last)
	}
	return tyFirst(errors.list(), max)
}

// tyFirst returns at most max of the errors.
func tyFirst(errors []*SyntaxError, max int) []*SyntaxError {
	return errors[:min(len(errors), max)]
}

// tyEnded returns tokens, with EOF after them if the caller left it out.
func tyEnded(tokens []Token) []Token {
	n := len(tokens)
	if n > 0 && tokens[n-1].Kind == 0 {
		return tokens
	}
	end := NoLoc.End
	if n > 0 {
		end = tokens[n-1].Loc.End
	}
	return append(tokens[:n:n], Token{Loc: Loc{end, end}})
}

// tyRun parses, and goes on after errors, up to max of them (0: the default). It returns the value,
// whether there is one, and the errors.
func tyRun(t *tyParseTables, state int, tokens []Token, max, maxDepth int, x tyCx) (any, bool, []*SyntaxError) {
	tokens = tyEnded(tokens)
	i := 0
	if maxDepth <= 0 {
		maxDepth = tyMaxDepth
	}
	if max <= 0 {
		max = tyMaxErrors
	}
	//@fx
	// In the fast loop there is one version of the states of the handlers, the current one. To go on after an
	// error takes those there were at every frame of the stack, so the parse starts again, with the loop that
	// keeps them. (Actions are pure.)
	start := tyStart(t, state, x).WithMaxDepth(maxDepth)
	if v, ok := tyFast(t, state, tokens, &i, maxDepth, x); ok {
		return v, true, nil
	}
	return tyGoOn(t, start, tokens, 0, max)
	//@plain
	//- v, cp, tok := tyFast(t, state, tokens, &i, maxDepth, x)
	//- if cp == nil {
	//- 	return v, true, nil
	//- }
	//- if tok != nil {
	//- 	cp = tyOffer(cp.(*InputNeeded).Env, tok)
	//- }
	//- return tyGoOn(t, cp, tokens, i, max)
	//@end
}

// tyGoOn is the rest of a parse, from the first error on. i: the number of tokens read.
//
// With #[repair], a repair is tried first, then the error symbol. Without it the error symbol is
// tried first. If neither helps, the parser still goes on to find more errors, but there is no value
// then: it leaves out a token of a lexical error, does without the value of an action that failed, and
// makes up tokens where one is missing. Actions run only where all their values are there.
func tyGoOn(t *tyParseTables, cp Checkpoint, tokens []Token, i int, max int) (any, bool, []*SyntaxError) {
	next := func() Token {
		if i == len(tokens) {
			i--
		}
		tok := tokens[i]
		i++
		return *t.check(&tok)
	}
	// Symbols a repair inserts, then tokens read ahead for repairs: offered before reading on
	var pending []tyInsert
	var buf []Token
	// The token after a repair is not repaired again: an action may fail there, and the parser would
	// find the same repair for ever. So this counts the tokens offered since the last repair.
	since := 2
	// The token being shifted is made up
	void := false
	// There is no value at the end
	lost := false
	for {
		if errors := tyFull(cp, max); errors != nil {
			return nil, false, errors
		}
		switch c := cp.(type) {
		case *InputNeeded:
			if len(pending) > 0 {
				ins := pending[0]
				pending = pending[1:]
				if ins.nt >= 0 {
					top := c.Env.top
					// If an action failed since the repair, the stack may be another one, where the nonterminal has no place
					to, ok := t.gotoOk(top.state, ins.nt)
					if !ok {
						continue
					}
					cp = tyDecide(c.Env.push(to, ins.tok.Value, ins.tok.Loc, top, false))
				} else {
					void = lost
					//@fx
					cp = tyOfferPlain(c.Env, &ins.tok)
					//@plain
					//- cp = tyOffer(c.Env, &ins.tok)
					//@end
				}
				continue
			}
			since++
			var tok Token
			if len(buf) > 0 {
				tok = buf[0]
				buf = buf[1:]
			} else {
				tok = next()
			}
			cp = tyOffer(c.Env, &tok)
		case *Shifting:
			if void {
				void = false
				top := c.After.top
				cp = tyDecide(c.After.push(top.state, nil, top.loc, top.below, true))
			} else {
				cp = c.Resume()
			}
		case *AboutToReduce:
			cp = c.Resume()
		case *HandlingError:
			may := !c.consume && since >= 2 && len(pending) == 0 && tyUnfit(c.Env)
			if may && t.repair {
				if env := tyTryRepair(c, true, &pending, &buf, next); env != nil {
					since = 0
					cp = &InputNeeded{env}
					continue
				}
			}
			if env := tyLeave(c); env != nil {
				cp = tyDecide(env)
				continue
			}
			if t.recovers {
				if s, _ := tyTryRecover(c); s != nil {
					cp = s
					continue
				}
			}
			lost = true
			if c.consume {
				cp = &InputNeeded{tyLeaveOut(c.Env)}
				continue
			}
			if c.reduce >= 0 {
				cp = tyDecide(tyReduceVoid(c))
				continue
			}
			if may {
				if env := tyTryRepair(c, false, &pending, &buf, next); env != nil {
					since = 0
					cp = &InputNeeded{env}
					continue
				}
			}
			cp = tyRecover(c)
		case *Accepted:
			if lost {
				return nil, false, tyFirst(c.Errors, max)
			}
			return c.Value, true, tyFirst(c.Errors, max)
		case *Rejected:
			return nil, false, tyFirst(c.Errors, max)
		}
	}
}

// tyLeaveOut is the parser without the lookahead. What follows from that is not reported for some tokens.
func tyLeaveOut(env *Env) *Env {
	c := env.with()
	c.lookahead = nil
	c.errShifts = tyErrShifts
	return c
}

// ---------------- Repairs ----------------
//
// The same search as the Python runtime: costs 1 to tyRepairCost, deletions from 0 up, insertions
// depth-first (nonterminals with #[missing] first, then terminals). A repair fits if the parser takes
// the next tyRepairCheck tokens after it. Of those of the smallest cost, the one with which it gets
// furthest in the next tyRepairTokens tokens is taken, or else the first. A repair whose value is kept
// (#[repair]) inserts only what has no value or a #[missing] one. The search stops after
// tyRepairBudget shifts and reductions, which are only simulated.

const (
	tyRepairCost   = 3
	tyRepairCheck  = 3
	tyRepairTokens = 12
	tyRepairBudget = 4000
)

// tyInsert is a symbol a repair inserts: a terminal (nt < 0) or a nonterminal with its value (in tok).
type tyInsert struct {
	nt  int
	tok Token
}

// tyRepairStep feeds a terminal on states only: 0 after a shift, 1 on accept, 2 on an error or
// without a budget.
func tyRepairStep(t *tyParseTables, top *tyFrame, kind int, budget *int) (int, *tyFrame) {
	for {
		*budget--
		code, ok := t.act(top.state, kind)
		if !ok || *budget < 0 {
			return 2, top
		}
		if code == -1 {
			return 1, top
		}
		if code >= 0 {
			return 0, &tyFrame{state: code, loc: top.loc, below: top}
		}
		p := t.prods[-code-2]
		f := top
		for i := 0; i < p.n; i++ {
			f = f.below
		}
		top = &tyFrame{state: t.gotoOf(f.state, p.lhs), loc: f.loc, below: f}
	}
}

// tyRepairCands lists what a repair may insert (a terminal k as k, a nonterminal n as -n - 1).
// keep: its value is kept.
func tyRepairCands(t *tyParseTables, keep bool) []int {
	var cands []int
	if keep {
		for _, x := range t.repairNts {
			cands = append(cands, -x[0]-1)
		}
	}
	for k := 2; k < len(t.repairTerms); k++ {
		if code := t.repairTerms[k]; code != -1 && !(keep && code == -3) {
			cands = append(cands, k)
		}
	}
	return cands
}

// tyTrial has the stacks that a repair is tried on, of which a value T is one end: one stack, or with
// #[glr] all that are alive. Nothing but states.
type tyTrial[T any] interface {
	// step feeds a terminal: 0 after a shift, 1 on accept, 2 on an error or without a budget
	step(top T, kind int, budget *int) (int, T)
	// push pushes a nonterminal
	push(top T, nt int) (T, bool)
	// What was made since a mark is no longer used after undo
	mark() int
	undo(mark int)
}

type tyLrTrial struct{ t *tyParseTables }

func (s tyLrTrial) step(top *tyFrame, kind int, budget *int) (int, *tyFrame) {
	return tyRepairStep(s.t, top, kind, budget)
}

func (s tyLrTrial) push(top *tyFrame, nt int) (*tyFrame, bool) {
	to, ok := s.t.gotoOk(top.state, nt)
	return &tyFrame{state: to, loc: top.loc, below: top}, ok
}

func (s tyLrTrial) mark() int { return 0 }
func (s tyLrTrial) undo(int)  {}

type tyRepairSearch[T any] struct {
	t      *tyParseTables
	s      tyTrial[T]
	toks   []Token
	cands  []int
	budget int
	// The best repair so far: the token that it gets to (-1: there is none), how many tokens are
	// deleted, and the symbols inserted
	best    int
	deleted int
	seq     []int
}

//@fx
// reach is the token that the parser gets to from token i, if a token is taken in any reading.
func (s *tyRepairSearch[T]) reach(top T, i int) int {
	far := i
	if i < len(s.toks) {
		for _, k := range s.t.readings(s.toks[i].Kind) {
			switch st, next := s.s.step(top, k, &s.budget); st {
			case 0:
				far = max(far, s.reach(next, i+1))
			case 1:
				far = len(s.toks)
			}
			if far == len(s.toks) {
				break
			}
		}
	}
	return far
}

//@end
// check looks at a repair. It returns true if none can be better.
func (s *tyRepairSearch[T]) check(top T, d int, seq []int) bool {
	n := len(s.toks)
	//@fx
	i := s.reach(top, d)
	//@plain
	//- i := d
	//- for i < n {
	//- 	var st int
	//- 	st, top = s.s.step(top, s.toks[i].Kind, &s.budget)
	//- 	if st == 2 {
	//- 		break
	//- 	}
	//- 	if st == 1 {
	//- 		i = n
	//- 	} else {
	//- 		i++
	//- 	}
	//- }
	//@end
	if i >= min(n, d+tyRepairCheck) && i > s.best {
		s.best, s.deleted, s.seq = i, d, append([]int{}, seq...)
	}
	return i == n
}

func (s *tyRepairSearch[T]) dfs(top T, n int, seq []int, d int) bool {
	mark := s.s.mark()
	if n == 0 {
		defer s.s.undo(mark)
		return s.check(top, d, seq)
	}
	for _, c := range s.cands {
		if s.budget <= 0 {
			return true
		}
		var next T
		var ok bool
		if c >= 0 {
			var st int
			st, next = s.s.step(top, c, &s.budget)
			ok = st == 0
		} else {
			s.budget--
			next, ok = s.s.push(top, -c-1)
		}
		if ok && s.dfs(next, n-1, append(seq, c), d) {
			return true
		}
		s.s.undo(mark)
	}
	return false
}

// tyFindRepair returns the number of tokens deleted and the symbols inserted, or ok = false.
func tyFindRepair[T any](t *tyParseTables, keep bool, stacks tyTrial[T], top T, toks []Token) (d int, seq []int, ok bool) {
	s := tyRepairSearch[T]{t: t, s: stacks, toks: toks, cands: tyRepairCands(t, keep), budget: tyRepairBudget, best: -1}
	seq = make([]int, 0, tyRepairCost)
search:
	for cost := 1; cost <= tyRepairCost && s.best < 0; cost++ {
		for d := 0; d <= cost; d++ {
			if d > 0 && (d >= len(toks) || toks[d-1].Kind == 0) {
				break
			}
			if s.dfs(top, cost-d, seq, d) {
				break search
			}
		}
	}
	return s.deleted, s.seq, s.best >= 0
}

// tyUnfit tells whether the error is a syntax error at the lookahead. Otherwise an action failed, which
// no edit of the input repairs.
func tyUnfit(env *Env) bool {
	t, s := env.tables, env.top.state
	if env.lookahead == nil || s >= t.reducing {
		return false
	}
	//@fx
	if env.read == 0 {
		return false
	}
	_, ok := t.act(s, env.read-1)
	//@plain
	//- _, ok := t.act(s, env.lookahead.Kind)
	//@end
	return !ok
}

// tyTryRepair repairs the error of h if possible (see _try_repair in the Python runtime), else it
// returns nil. keep: the value is kept.
func tyTryRepair(h *HandlingError, keep bool, pending *[]tyInsert, buf *[]Token, next func() Token) *Env {
	e := h.Env
	//@fx
	x := &tyHost{Externs: e.externs}
	//@plain
	//- x := e.externs
	//@end
	how := tyApplyRepair[*tyFrame](e.tables, keep, tyLrTrial{e.tables}, e.top, e.lookahead, pending, buf, next, x)
	if how == "" {
		return nil
	}
	c := e.unread(e.top)
	if h.Error != nil {
		c.errors = c.errors.add(tyRepaired(h.Error, keep, how))
	}
	c.lookahead = nil
	return c
}

func tyRepaired(err *SyntaxError, keep bool, how string) *SyntaxError {
	if !keep {
		return err
	}
	return tyError(err.Loc, tyMsg("{0} (repaired by {1})", tySaid(err), how), err.Expected, err.Found)
}

// tyApplyRepair looks for a repair before the token la. If there is one, pending gets what it inserts, buf
// what is read after that, and the result says what it does. Otherwise the result is "".
func tyApplyRepair[T any](t *tyParseTables, keep bool, stacks tyTrial[T], top T, lookahead *Token, pending *[]tyInsert, buf *[]Token, next func() Token, x tyCx) (how string) {
	la := *lookahead
	toks := []Token{la}
	for len(toks) < tyRepairTokens && toks[len(toks)-1].Kind != 0 {
		k := len(toks) - 1
		if k == len(*buf) {
			*buf = append(*buf, next())
		}
		if (*buf)[k].Kind == 1 {
			break
		}
		toks = append(toks, (*buf)[k])
	}
	d, seq, ok := tyFindRepair(t, keep, stacks, top, toks)
	if !ok {
		return ""
	}
	at := toks[d].Loc.Start
	loc := Loc{at, at}
	var inserted []tyInsert
	defer func() {
		if r := recover(); r != nil {
			switch r.(type) {
			case *tyActionError, *ActionError:
				how = ""
			default:
				panic(r)
			}
		}
	}()
	for _, c := range seq {
		if c >= 0 {
			var v any
			if code := t.repairTerms[c]; code >= 0 && keep {
				v = t.prods[code].fn(nil, nil, loc, x)
			}
			inserted = append(inserted, tyInsert{-1, Token{Kind: c, Value: v, Loc: loc, Text: ""}})
		} else {
			for _, nt := range t.repairNts {
				if nt[0] == -c-1 {
					v := t.prods[nt[1]].fn(nil, nil, loc, x)
					inserted = append(inserted, tyInsert{-c - 1, Token{Value: v, Loc: loc}})
				}
			}
		}
	}
	var names, deleted []string
	for _, c := range seq {
		if c >= 0 {
			names = append(names, tyText(t.termNames[c]))
		} else {
			names = append(names, tyText(t.ntNames[-c-1]))
		}
	}
	for _, tok := range toks[:d] {
		if tok.Kind == 0 {
			deleted = append(deleted, tyText("end of input"))
		} else {
			deleted = append(deleted, tyText(t.termNames[tok.Kind]))
		}
	}
	switch {
	case len(deleted) == 0:
		how = tyMsg("inserting {0}", strings.Join(names, " "))
	case len(names) == 0:
		how = tyMsg("deleting {0}", strings.Join(deleted, " "))
	default:
		how = tyMsg("replacing {0} with {1}", strings.Join(deleted, " "), strings.Join(names, " "))
	}
	if d > 0 {
		*buf = (*buf)[d-1:]
	} else {
		*buf = append([]Token{la}, *buf...)
	}
	*pending = append(*pending, inserted...)
	return how
}

// ---------------- GLR ----------------
//
// A graph-structured stack; reductions are recorded as derivations and evaluated after the parse,
// once ambiguities are resolved. See the Python runtime: every language runs the same algorithm.

// The work of the parser is limited: it makes at most this many reductions for each token it has
// read, and for tyGlrTokens more. (C++ takes about 10 per token.)
const (
	tyGlrLimit  = 200
	tyGlrTokens = 1000
)

type tyGNode struct {
	state int
	end   Pos
	at    int // the number of the token it was reached with
	edges []*tyGEdge
	up    *tyGEdge // the last edge that leads here
}

type tyGDeriv struct {
	prod int
	kids []*tyGEdge
	end  Pos
}

type tyGEdge struct {
	num    int // in the order they are made
	above  *tyGNode
	to     *tyGNode
	up     *tyGEdge // the edge made before this one that leads to the same node
	leaf   *Token
	derivs []*tyGDeriv
	score  int       // number of #[prefer] productions in the best reading (-1: not computed yet)
	best   *tyGDeriv // the first of the best readings, and how many there are
	ties   int
	done   bool
	value  any
	loc    Loc
	depth  int // of the value
	// There is no value: it has a token made up to find more errors, or its action failed
	void bool
}

func tyGlrActions(t *tyParseTables, state, kind int) []int {
	code, ok := t.act(state, kind)
	if !ok {
		return nil
	}
	return append([]int{code}, t.extra[[2]int{state, kind}]...)
}

type tyGPath struct {
	pred *tyGNode
	kids []*tyGEdge
}

// tyGWalk finds the paths for a reduction: with `via`, only those through that edge. All edges are
// numbered below `bound`, so each path is found once, by its newest edge. `empty` has the edges
// made at this token that lead to a node of this token (readings of nothing). `work` counts the
// reductions, of which there may be `max`.
type tyGWalk struct {
	via       *tyGEdge
	bound     int
	empty     []*tyGEdge
	kids      []*tyGEdge // from right to left
	out       []tyGPath
	work, max int
}

func (w *tyGWalk) walk(node *tyGNode, k int) {
	if k == 0 {
		w.work++
		ks := make([]*tyGEdge, len(w.kids))
		for i := range w.kids {
			ks[i] = w.kids[len(w.kids)-1-i]
		}
		w.out = append(w.out, tyGPath{node, ks})
		return
	}
	for _, e := range node.edges {
		if e.num >= w.bound || w.work > w.max {
			break
		}
		w.kids = append(w.kids, e)
		w.walk(e.to, k-1)
		w.kids = w.kids[:len(w.kids)-1]
	}
}

// find walks to `via`: only an edge made at this token leads to a node that it may start from.
func (w *tyGWalk) find(node *tyGNode, k int) {
	if k == 0 {
		return
	}
	for _, e := range w.empty {
		if e.num >= w.via.num || w.work > w.max {
			break
		}
		if e.above == node {
			w.kids = append(w.kids, e)
			w.find(e.to, k-1)
			w.kids = w.kids[:len(w.kids)-1]
		}
	}
	if w.via.above == node {
		w.kids = append(w.kids, w.via)
		w.walk(w.via.to, k-1)
		w.kids = w.kids[:len(w.kids)-1]
	}
}

type tyGItem struct {
	n     *tyGNode
	p     int
	via   *tyGEdge
	bound int
}

// tyGraph makes the edges
type tyGraph struct {
	t     *tyParseTables
	num   int // of edges
	queue []tyGItem
	// While something is only tried, the edges made for that
	trial bool
	made  []*tyGEdge
}

func (g *tyGraph) edge(above, to *tyGNode, leaf *Token, derivs []*tyGDeriv) *tyGEdge {
	e := &tyGEdge{num: g.num, above: above, to: to, up: to.up, leaf: leaf, derivs: derivs, score: -1}
	g.num++
	to.up = e
	above.edges = append(above.edges, e)
	if g.trial {
		g.made = append(g.made, e)
	}
	return e
}

func (g *tyGraph) mark() int { return len(g.made) }

// undo forgets the edges tried since a mark.
func (g *tyGraph) undo(mark int) {
	for i := len(g.made) - 1; i >= mark; i-- {
		e := g.made[i]
		e.to.up = e.up
		g.made[i] = nil
	}
	g.made = g.made[:mark]
}

// reduce makes every reduction that terminal kind allows on the stacks that end in the nodes frontier, and
// returns these and the nodes the reductions lead to. False if there are too many.
func (g *tyGraph) reduce(w *tyGWalk, frontier []*tyGNode, kind int) ([]*tyGNode, bool) {
	t := g.t
	live := len(frontier)
	frontier = frontier[:live:live]
	at, end := frontier[0].at, frontier[0].end
	w.empty = w.empty[:0]
	queue := g.queue[:0]
	first := g.num // the first edge of this token
	for _, n := range frontier {
		for _, code := range tyGlrActions(t, n.state, kind) {
			if code <= -2 {
				queue = append(queue, tyGItem{n, -code - 2, nil, g.num})
			}
		}
	}
	for qi := 0; qi < len(queue); qi++ {
		it := queue[qi]
		p := t.prods[it.p]
		w.via, w.bound, w.out = it.via, it.bound, w.out[:0]
		if it.via == nil {
			w.walk(it.n, p.n)
		} else {
			w.find(it.n, p.n)
		}
		if w.work > w.max {
			return frontier, false
		}
		for _, path := range w.out {
			pred := path.pred
			s2 := t.gotoOf(pred.state, p.lhs)
			d := &tyGDeriv{it.p, path.kids, pred.end}
			var m *tyGNode
			// Not one of the first: if a repair inserted a nonterminal, that is a phrase of its own
			for _, xn := range frontier[live:] {
				if xn.state == s2 {
					m = xn
					break
				}
			}
			if m == nil {
				m = &tyGNode{state: s2, end: end, at: at}
				e := g.edge(m, pred, nil, []*tyGDeriv{d})
				if pred.at == at {
					w.empty = append(w.empty, e)
				}
				frontier = append(frontier, m)
				for _, code := range tyGlrActions(t, s2, kind) {
					if code <= -2 {
						queue = append(queue, tyGItem{m, -code - 2, nil, g.num})
					}
				}
				continue
			}
			old := pred.up
			for old != nil && old.num >= first && old.above != m {
				old = old.up
			}
			if old != nil && old.num >= first {
				// Another reading of the same symbol over the same input
				old.derivs = append(old.derivs, d)
				continue
			}
			e := g.edge(m, pred, nil, []*tyGDeriv{d})
			// Paths through the new edge may allow reductions already done elsewhere: from its
			// node, and from those that readings of nothing lead there from
			for _, xn := range frontier {
				if xn != m && len(w.empty) == 0 {
					continue
				}
				for _, code := range tyGlrActions(t, xn.state, kind) {
					if code <= -2 && t.prods[-code-2].n > 0 {
						queue = append(queue, tyGItem{xn, -code - 2, e, g.num})
					}
				}
			}
			if pred.at == at {
				w.empty = append(w.empty, e)
			}
		}
	}
	g.queue = queue
	return frontier, true
}

// push pushes a symbol on the stacks: to its state in next, or into a new node there.
func (g *tyGraph) push(next []*tyGNode, n *tyGNode, state int, leaf *Token, end Pos) []*tyGNode {
	var m *tyGNode
	for _, xn := range next {
		if xn.state == state {
			m = xn
			break
		}
	}
	if m == nil {
		m = &tyGNode{state: state, end: end, at: n.at + 1}
		next = append(next, m)
	}
	g.edge(m, n, leaf, nil)
	return next
}

// shift returns the nodes after a terminal: none if no stack takes it.
func (g *tyGraph) shift(frontier []*tyGNode, kind int, leaf *Token, end Pos) []*tyGNode {
	var next []*tyGNode
	for _, n := range frontier {
		for _, code := range tyGlrActions(g.t, n.state, kind) {
			if code >= 0 {
				next = g.push(next, n, code, leaf, end)
			}
		}
	}
	return next
}

// insert returns the nodes after a nonterminal.
func (g *tyGraph) insert(frontier []*tyGNode, nt int, leaf *Token, end Pos) []*tyGNode {
	var next []*tyGNode
	for _, n := range frontier {
		if to, ok := g.t.gotoOk(n.state, nt); ok {
			next = g.push(next, n, to, leaf, end)
		}
	}
	return next
}

// tyGlrHas tells whether one of the nodes has an action from least on, up to most, for the terminal.
func tyGlrHas(t *tyParseTables, frontier []*tyGNode, kind, least, most int) bool {
	for _, n := range frontier {
		for _, code := range tyGlrActions(t, n.state, kind) {
			if code >= least && code <= most {
				return true
			}
		}
	}
	return false
}

// tyGlrTrial has the stacks for a repair, in the graph itself: what is tried is taken back.
type tyGlrTrial struct{ *tyGraph }

func (g tyGlrTrial) step(top []*tyGNode, kind int, budget *int) (int, []*tyGNode) {
	*budget--
	if *budget < 0 {
		return 2, nil
	}
	w := tyGWalk{max: *budget}
	all, ok := g.reduce(&w, top, kind)
	*budget -= w.work
	if !ok {
		return 2, nil
	}
	if tyGlrHas(g.t, all, kind, -1, -1) {
		return 1, all
	}
	next := g.shift(all, kind, nil, NoLoc.End)
	if next == nil {
		return 2, nil
	}
	return 0, next
}

func (g tyGlrTrial) push(top []*tyGNode, nt int) ([]*tyGNode, bool) {
	next := g.insert(top, nt, nil, NoLoc.End)
	return next, next != nil
}

// takes tells whether a stack that ends in one of the nodes from takes terminal kind. Not ok if this
// takes more than steps reductions, which are taken from it.
func (g *tyGraph) takes(from []*tyGNode, kind int, steps *int) (takes, ok bool) {
	g.trial = true
	mark := g.mark()
	w := tyGWalk{max: *steps}
	all, ok := g.reduce(&w, from, kind)
	*steps -= w.work
	takes = ok && tyGlrHas(g.t, all, kind, -1, math.MaxInt)
	g.undo(mark)
	g.trial = false
	return takes, ok
}

// tyGlrSyntaxError: the first live nodes of the frontier are those before the reductions that the
// token caused: what they take is expected. What was just read is that of the first stack that died.
func tyGlrSyntaxError(g *tyGraph, frontier []*tyGNode, live int, tok *Token) *SyntaxError {
	t := g.t
	kind := tok.Kind
	var dead []*tyGNode
	for _, n := range frontier {
		if len(tyGlrActions(t, n.state, kind)) == 0 {
			dead = append(dead, n)
		}
	}
	if len(dead) == 0 {
		dead = frontier
	}
	s := dead[0].state
	found := "end of input"
	if kind != 0 {
		found = t.termNames[kind]
	}
	var kinds []int
	for k := range t.termNames {
		if k == 1 {
			continue
		}
		steps := tyTrialSteps
		if takes, ok := g.takes(frontier[:live], k, &steps); takes || !ok {
			kinds = append(kinds, k)
		}
	}
	at := []int{s}
	for _, n := range frontier {
		at = append(at, n.state)
	}
	desc, _ := tyDescribe(t, at, kinds, kinds)
	return tyError(tok.Loc, tyUnexpected(desc, t.errInfo(s).ctx, tyText(found)), tyNamesOf(t, kinds), found)
}

func tyGlrSpan(e *tyGEdge) Loc {
	last := e
	for last.leaf == nil && len(last.derivs[0].kids) > 0 {
		last = last.derivs[0].kids[len(last.derivs[0].kids)-1]
	}
	var end Pos
	if last.leaf != nil {
		end = last.leaf.Loc.End
	} else {
		end = last.derivs[0].end
	}
	// The first token that is not empty
	todo := []*tyGEdge{e}
	for len(todo) > 0 {
		e = todo[len(todo)-1]
		todo = todo[:len(todo)-1]
		if e.leaf == nil {
			for k := len(e.derivs[0].kids) - 1; k >= 0; k-- {
				todo = append(todo, e.derivs[0].kids[k])
			}
		} else if l := e.leaf.Loc; l.Start != l.End {
			return Loc{l.Start, end}
		}
	}
	return Loc{end, end}
}

type tyGScore struct {
	e     *tyGEdge
	ready bool
}

// tyGlrScores finds the best readings of every edge below root, and scores it by them: the number of
// #[prefer] productions they contain. The highest score is the best.
func tyGlrScores(t *tyParseTables, root *tyGEdge) {
	stack := []tyGScore{{root, false}}
	for len(stack) > 0 {
		it := stack[len(stack)-1]
		stack = stack[:len(stack)-1]
		e := it.e
		if e.score >= 0 {
			continue
		}
		if e.leaf != nil {
			e.score = 0
			continue
		}
		if !it.ready {
			stack = append(stack, tyGScore{e, true})
			for _, d := range e.derivs {
				for _, k := range d.kids {
					if k.score < 0 {
						stack = append(stack, tyGScore{k, false})
					}
				}
			}
			continue
		}
		score := -1
		for _, d := range e.derivs {
			s := 0
			if t.prefer[d.prod] {
				s = 1
			}
			for _, k := range d.kids {
				s += k.score
			}
			if s > score {
				score, e.best, e.ties = s, d, 0
			}
			if s == score {
				e.ties++
			}
		}
		e.score = score
	}
}

// tySeen gets what the chosen readings are made of: the tokens (true) and productions (false).
type tySeen func(token bool, i int, loc Loc)

// tyGlrEval runs the actions of the chosen readings, children first and left to right. What has no value
// because of an error is void, and so is what it is a part of, whose action does not run. If only what the
// readings are made of is asked for (seen), that an action fails is no error.
func tyGlrEval(t *tyParseTables, root *tyGEdge, errors []*SyntaxError, maxErrors, maxDepth int, x tyCx, seen tySeen) (any, bool, []*SyntaxError) {
	// After a syntax error, only the input as repaired may be ambiguous: the first reading does
	first := len(errors) > 0
	tyGlrScores(t, root)
	stack := []*tyGEdge{root}
	for len(stack) > 0 {
		e := stack[len(stack)-1]
		if e.done {
			stack = stack[:len(stack)-1]
			continue
		}
		if e.leaf != nil {
			e.value, e.loc, e.done = e.leaf.Value, e.leaf.Loc, true
			stack = stack[:len(stack)-1]
			if seen != nil {
				seen(true, e.leaf.Kind, e.loc)
			}
			continue
		}
		d := e.best
		var info *SyntaxError
		if e.ties > 1 && !first {
			e.loc = tyGlrSpan(e)
			name := t.ntNames[t.prods[d.prod].lhs]
			info = tyError(e.loc, tyMsg("ambiguous input: {0} ways to read this as {1}", strconv.Itoa(e.ties), tyText(name)), []string{}, "")
		} else {
			pushed := false
			for k := len(d.kids) - 1; k >= 0; k-- {
				if !d.kids[k].done {
					stack = append(stack, d.kids[k])
					pushed = true
				}
			}
			if pushed {
				continue
			}
			vals := make([]any, len(d.kids))
			locs := make([]Loc, len(d.kids))
			for k, kid := range d.kids {
				vals[k] = kid.value
				locs[k] = kid.loc
				e.void = e.void || kid.void
			}
			e.loc = Loc{d.end, d.end}
			if len(locs) > 0 {
				e.loc = tyCovered(locs)
			}
			if seen != nil {
				seen(false, d.prod, e.loc)
			}
			if !e.void {
				p := &t.prods[d.prod]
				if len(p.nesting) > 0 {
					for _, k := range p.nesting[1:] {
						e.depth = max(e.depth, d.kids[k].depth)
					}
					e.depth += int(p.nesting[0])
				} else if p.n == 1 {
					e.depth = d.kids[0].depth
				}
				e.value, info = tyCall(p.fn, vals, locs, e.loc, e.depth, maxDepth, x)
				if info != nil && seen != nil {
					e.void, e.depth, info = true, 0, nil
				}
			}
		}
		if info != nil {
			e.void, e.depth = true, 0
			if errors = append(errors, info); len(errors) >= maxErrors {
				return nil, false, errors
			}
		}
		e.done = true
		stack = stack[:len(stack)-1]
	}
	return root.value, !root.void, errors
}

// tyGlr is the GLR parser between two tokens.
type tyGlr struct {
	tyGraph
	frontier []*tyGNode // the nodes that the stacks end in
	// The frontier after each symbol that was pushed. Nothing changes these nodes, so the parser can go
	// back to any of them.
	history [][]*tyGNode
	// For places in it, what errorPlace found from there
	errorPlaces []int
	// As in Env
	errShifts, nest int
	// Repairs, as in tyGoOn
	pending []tyInsert
	buf     []Token
}

func (p *tyGlr) advance(next []*tyGNode) {
	p.history = append(p.history, next)
	p.frontier = next
}

// errorPlace returns the last place where a stack takes the error symbol, and which is not within brackets
// that were closed since, or -1. What is found is kept for the places that were looked at, so each is
// looked at once.
func (p *tyGlr) errorPlace() int {
	// (0: not looked at, else 2 more than the place)
	p.errorPlaces = append(p.errorPlaces, make([]int, len(p.history)-len(p.errorPlaces))...)
	var seen []int
	found := -1
	for i := len(p.history) - 1; i >= 0; i-- {
		if p.errorPlaces[i] != 0 {
			found = p.errorPlaces[i] - 2
			break
		}
		seen = append(seen, i)
		steps := tyTrialSteps
		if takes, _ := p.takes(p.history[i], 1, &steps); takes {
			found = i
			break
		}
		// Past the brackets that end here
		for closed := min(p.bracket(i), 0); closed < 0 && i > 0; closed += p.bracket(i) {
			i--
		}
	}
	for _, i := range seen {
		p.errorPlaces[i] = found + 2
	}
	return found
}

// takesAfterError tells whether a stack takes the error symbol at the place, and then terminal kind, as takes.
func (p *tyGlr) takesAfterError(place, kind int, steps *int) (takes, ok bool) {
	*steps--
	if *steps < 0 {
		return false, false
	}
	p.trial = true
	mark := p.mark()
	w := tyGWalk{max: *steps}
	all, ok := p.reduce(&w, p.history[place], 1)
	*steps -= w.work
	if ok {
		if next := p.shift(all, 1, nil, NoLoc.End); next != nil {
			w = tyGWalk{max: *steps}
			all, ok = p.reduce(&w, next, kind)
			*steps -= w.work
			takes = ok && tyGlrHas(p.t, all, kind, -1, math.MaxInt)
		}
	}
	p.undo(mark)
	p.trial = false
	return takes, ok
}

// leavePlace returns where the parser goes on if the token ends what has the error, as tyLeave: the place, or
// -1, and whether the error symbol comes first there.
func (p *tyGlr) leavePlace(kind int) (place int, isError bool) {
	closes := p.t.brackets[kind] == -1
	if !closes && !p.t.recovers {
		return -1, false
	}
	steps := tyTrialSteps
	closed := 0
	left := false
	for i := len(p.history) - 1; i >= 0; i-- {
		if closed == 0 && closes {
			if takes, ok := p.takes(p.history[i], kind, &steps); !ok {
				return -1, false
			} else if takes {
				return i, false
			}
		}
		if closed == 0 && (closes || left) && i+1 < len(p.history) {
			if takes, ok := p.takesAfterError(i, kind, &steps); !ok {
				return -1, false
			} else if takes {
				return i, true
			}
		}
		steps--
		if steps < 0 {
			return -1, false
		}
		closed += p.bracket(i)
		if closed > 0 {
			info := p.t.errInfo(p.history[i][0].state)
			if !p.t.recovers || info.bracket == kind || p.t.inCategory(info.inside, kind) {
				return -1, false
			}
			closed = 0
			left = true
		}
	}
	return -1, false
}

// bracket is 1 if an opening bracket was pushed last at the place, -1 for a closing one, else 0.
func (p *tyGlr) bracket(place int) int {
	return max(-1, min(p.t.errInfo(p.history[place][0].state).bracket, 1))
}

func (p *tyGlr) back(place int) {
	clear(p.history[place+1:])
	p.history = p.history[:place+1]
	p.errorPlaces = p.errorPlaces[:min(len(p.errorPlaces), place+1)]
	p.frontier = p.history[place]
}

// recover goes back to the last place that takes the error symbol, and shifts it instead of what was read
// since and, if it is discarded, the token. As tyTryRecover.
func (p *tyGlr) recover(tok *Token, info *SyntaxError) bool {
	// Recovery just happened and this token still does not fit: discard it
	again := tok.Kind != 1 && p.errShifts == tyErrShifts
	if again && tok.Kind == 0 {
		return false
	}
	place := p.errorPlace()
	if place < 0 {
		return false
	}
	if !again {
		p.nest = 0
	} else if b := p.t.brackets[tok.Kind]; b == 1 {
		p.nest++
	} else if b == -1 {
		p.nest = max(p.nest, 1) - 1
	}
	p.shiftError(place, tok.Loc, info)
	p.errShifts = tyErrShifts
	if !again && tok.Kind != 1 {
		p.buf = append([]Token{*tok}, p.buf...)
	}
	return true
}

// shiftError goes back to the place, and shifts the error symbol instead of what was read since and what is
// at last.
func (p *tyGlr) shiftError(place int, last Loc, info *SyntaxError) {
	start := last.Start
	if place+1 < len(p.history) {
		start = p.history[place+1][0].edges[0].leaf.Loc.Start
	}
	p.back(place)
	err := &Token{Kind: 1, Value: info, Loc: Loc{start, last.End}}
	all, _ := p.reduce(&tyGWalk{max: math.MaxInt}, p.frontier, 1)
	p.advance(p.shift(all, 1, err, err.Loc.End))
}

// tyGlrRun parses with the GLR parser, and goes on after errors as tyGoOn, up to maxErrors of them. limit:
// reductions per token. (0: the default for both.)
func tyGlrRun(t *tyParseTables, state int, tokens []Token, maxErrors, limit, maxDepth int, x tyCx) (any, bool, []*SyntaxError) {
	return tyGlrParse(t, state, tokens, maxErrors, limit, maxDepth, x, nil)
}

// tyGlrParse is tyGlrRun with seen, see tyGlrEval.
func tyGlrParse(t *tyParseTables, state int, tokens []Token, maxErrors, limit, maxDepth int, x tyCx, seen tySeen) (any, bool, []*SyntaxError) {
	if limit <= 0 {
		limit = tyGlrLimit
	}
	if maxErrors <= 0 {
		maxErrors = tyMaxErrors
	}
	if maxDepth <= 0 {
		maxDepth = tyMaxDepth
	}
	tokens = tyEnded(tokens)
	i := 0
	next := func() Token {
		tok := tokens[i]
		i++
		return *t.check(&tok)
	}
	p := tyGlr{tyGraph: tyGraph{t: t}}
	p.advance([]*tyGNode{{state: state, end: NoLoc.End}})
	var errors []*SyntaxError
	w := tyGWalk{}
	count := tyGlrTokens
	// There is no value at the end
	lost := false
	for {
		made := false
		// (Its own variable in each round, since the leaves point to it)
		var tok Token
		if len(p.pending) > 0 {
			ins := p.pending[0]
			p.pending = p.pending[1:]
			tok = ins.tok
			if ins.nt >= 0 {
				p.advance(p.insert(p.frontier, ins.nt, &tok, tok.Loc.End))
				continue
			}
			made = lost
		} else if len(p.buf) > 0 {
			tok = p.buf[0]
			p.buf = p.buf[1:]
		} else {
			tok = next()
		}
		kind := tok.Kind
		if kind == 1 {
			// An error token from the lexer has already been diagnosed
			info := tyTokenError(&tok)
			if errors = append(errors, info); len(errors) >= maxErrors {
				return nil, false, errors
			}
			if !t.recovers || !p.recover(&tok, info) {
				// Leave it out
				lost = true
				p.errShifts = tyErrShifts
			}
			continue
		}
		count++
		w.max = math.MaxInt
		if limit <= math.MaxInt/count {
			w.max = limit * count
		}
		frontier, ok := p.reduce(&w, p.frontier, kind)
		if !ok {
			info := tyError(tok.Loc, tyMsg("too ambiguous: gave up after {0} reductions", strconv.Itoa(w.max)), []string{}, "")
			return nil, false, append(errors, info)
		}
		if kind == 0 {
			for _, n := range frontier {
				if tyGlrHas(t, []*tyGNode{n}, 0, -1, -1) {
					v, ok, errors := tyGlrEval(t, n.edges[0], errors, maxErrors, maxDepth, x, seen)
					if lost || !ok {
						return nil, false, errors
					}
					return v, true, errors
				}
			}
		}
		if to := p.shift(frontier, kind, &tok, tok.Loc.End); to != nil {
			if made {
				for _, n := range to {
					for _, e := range n.edges {
						e.void = true
					}
				}
			}
			p.advance(to)
			p.errShifts = max(p.errShifts, 1) - 1
			continue
		}
		// No stack takes the token. As in tyGoOn, right after an error this is not reported
		var info *SyntaxError
		found := len(errors)
		if p.errShifts == 0 {
			info = tyGlrSyntaxError(&p.tyGraph, frontier, len(p.frontier), &tok)
			if found++; found >= maxErrors {
				return nil, false, append(errors, info)
			}
		}
		repair := func(keep bool) string {
			p.trial = true
			how := tyApplyRepair[[]*tyGNode](t, keep, tyGlrTrial{&p.tyGraph}, p.frontier, &tok, &p.pending, &p.buf, next, x)
			p.undo(0)
			p.trial = false
			return how
		}
		if t.repair {
			if how := repair(true); how != "" {
				if info != nil {
					errors = append(errors, tyRepaired(info, true, how))
				}
				continue
			}
		}
		if info != nil {
			errors = append(errors, info)
		}
		if p.errShifts == tyErrShifts && p.nest == 0 {
			if place, isError := p.leavePlace(kind); place >= 0 {
				if isError {
					// What was dropped ends where the last symbol ends
					end := p.frontier[0].end
					p.shiftError(place, Loc{end, end}, errors[len(errors)-1])
				} else {
					p.back(place)
				}
				p.buf = append([]Token{tok}, p.buf...)
				continue
			}
		}
		if t.recovers && p.recover(&tok, errors[len(errors)-1]) {
			continue
		}
		lost = true
		if repair(false) == "" {
			return nil, false, errors
		}
	}
}

// #if dialects
// ---------------- Other dialects ----------------
//
// After a syntax error the text is read with the tables of the other configurations of the features,
// the nearest first, until one takes all of it. What that one uses and the chosen one does not have is why the
// text is an error: see docs/DESIGN.md §7.7. Reading runs no actions and makes no values but those of
// tokens. Every runtime does the same.

// tyDialectTables: conditions are numbers, 0 for what is in every dialect.
type tyDialectTables struct {
	table func(config int) *tyParseTables
	lexer func(config int) *tyLexTables
	// What needs the condition ("": nothing to call it), and its text ("": something else is to blame)
	whens [][2]string
	// holds[when*configs+config]: 1 if it holds
	holds   []uint8
	configs int
	// The condition of each production, and where it is in the grammar with those of its symbols
	prods [][2]uint16
	terms []uint16
	// The conditions of the states of the lexer that accept a skip with one
	skips map[int]int
	// The configurations to try for each
	tries [][]int
}

func (d *tyDialectTables) has(when, config int) bool {
	return when == 0 || d.holds[when*d.configs+config] != 0
}

// tyNote is a place that needs a condition, by its number.
type tyNote struct {
	loc  Loc
	when int
}

// tySkip is a piece of the text that a lexer skips: one match, or all until the lexical context that it enters is left.
type tySkip struct {
	// Where it starts and ends
	start, end int
	// The skips in it that the chosen dialect does not have
	notes []tyNote
}

// skipsOf is what the lexer skips in the text.
func (d *tyDialectTables) skipsOf(chosen int, l *tyLexTables, text string) []tySkip {
	var out []tySkip
	var far tyFar
	pos := StartPos
	// The piece that is being read, if there is one
	var piece tySkip
	open := false
	//@if contexts
	// The lexical contexts that were entered; how many there are around the piece, and around the last noted
	// skip while its context lasts (-1: there is none)
	var contexts tyContexts
	around, noted := 0, -1
	//@end
	for pos.Offset < len(text) {
		//@if contexts
		state := contexts.start(l)
		n, acc := far.match(l, state, text, pos.Offset)
		//@else
		//@- state := l.start
		//@- n, acc := far.match(l, text, pos.Offset)
		//@end
		for i := pos.Offset; i < pos.Offset+n; i++ {
			state = l.step(state, text[i])
		}
		end := tyAdvance(text, pos, max(n, 1))
		kind := int(acc)
		//@if contexts
		depth := len(contexts)
		if kind >= l.specialFrom {
			special := l.special[kind-l.specialFrom]
			kind = special[0]
			if special[2] > 1 {
				contexts = append(contexts, tyContext{special[2] - 2, pos})
			} else {
				contexts.step(special[2], pos)
			}
		}
		//@end
		//@if kept
		skip := kind == 1 || kind >= l.kinds
		//@else
		//@- skip := kind == 1
		//@end
		if !skip {
			open = false
			//@if contexts
			noted = -1
			//@end
			pos = end
			continue
		}
		if !open {
			open = true
			piece = tySkip{start: pos.Offset}
			//@if contexts
			around = depth
			//@end
		}
		w := d.skips[state]
		//@if contexts
		if noted >= 0 {
			w = 0
		}
		//@end
		if !d.has(w, chosen) {
			piece.notes = append(piece.notes, tyNote{Loc{pos, end}, w})
			//@if contexts
			noted = depth
			//@end
		}
		//@if contexts
		if len(contexts) <= noted {
			noted = -1
		}
		open = len(contexts) > around
		//@else
		//@- open = false
		//@end
		if !open {
			piece.end = end.Offset
			out = append(out, piece)
		}
		pos = end
	}
	return out
}

// noteSkips gives the skips of the text as another dialect that the chosen one does not have, unless it skips the
// same text.
func (d *tyDialectTables) noteSkips(chosen, other int, text string) []tyNote {
	if len(d.skips) == 0 || d.lexer(chosen) == d.lexer(other) {
		return nil
	}
	theirs := d.skipsOf(chosen, d.lexer(other), text)
	some := false
	for _, p := range theirs {
		some = some || len(p.notes) > 0
	}
	if !some {
		return nil
	}
	mine := d.skipsOf(chosen, d.lexer(chosen), text)
	var notes []tyNote
	// What the chosen dialect skips without a token between
	start, end := 0, 0
	for _, p := range theirs {
		if len(p.notes) == 0 {
			continue
		}
		for ; end < p.end && len(mine) > 0; mine = mine[1:] {
			if mine[0].start != end {
				start = mine[0].start
			}
			end = mine[0].end
		}
		if start > p.start || end < p.end {
			notes = append(notes, p.notes...)
		}
	}
	return notes
}

func tyRelex(l *tyLexTables, text string, x Externs) []Token {
	//@if kept
	return tyLex(l, text, x, nil)
	//@else
	//@- return tyLex(l, text, x)
	//@end
}

// implies tells whether the condition a is enough for b.
func (d *tyDialectTables) implies(a, b int) bool {
	for k := 0; k < d.configs; k++ {
		if d.has(a, k) && !d.has(b, k) {
			return false
		}
	}
	return true
}

// note adds a place that needs a condition, unless the chosen dialect has it. If something else that begins there
// needs one too, only the stronger one counts, by the better name.
func (d *tyDialectTables) note(chosen int, notes *[]tyNote, at Loc, w int) {
	if d.has(w, chosen) {
		return
	}
	for i := range *notes {
		n := &(*notes)[i]
		if n.loc.Start.Offset != at.Start.Offset {
			continue
		}
		enough, needed := d.implies(n.when, w), d.implies(w, n.when)
		if needed && (!enough || d.whens[w][0] != "") {
			n.when = w
		}
		if enough || needed {
			return
		}
	}
	*notes = append(*notes, tyNote{at, w})
}

// #end
// #if lr-dialects
// tySpan is a symbol of the text read as another dialect: a terminal k as k, a nonterminal n as -n - 1; the
// tokens from first to end that it stands for; and how many phrases were found up to its end.
type tySpan struct{ sym, first, end, upto int }

// tyPhrase is a phrase of a production that the chosen dialect does not have. from: the first phrase in it.
type tyPhrase struct {
	prod  int
	span  tySpan
	parts []tySpan
	from  int
}

// tyFound is a phrase that the chosen dialect does not have, with the token where it fails (-1: its condition says
// nothing).
type tyFound struct{ phrase, at int }

// tyToken is a token as the terminal that it is read as.
type tyToken struct {
	Kind int
	Loc  Loc
}

// tyReading is the text read as another dialect, against the tables of the chosen one.
type tyReading struct {
	d      *tyDialectTables
	chosen int
	t      *tyParseTables
	tokens []tyToken
	// Inner ones and those further left first
	phrases []tyPhrase
	// The symbols on the stack of the other dialect
	symbols []tySpan
	// Stacks of states: each state with the index of the one below it, the bottom with its own
	stacks [][2]int
	// For each nonterminal, once it is known, a state that can go on after it and the one that this leads to (-1:
	// none). What a phrase can be does not depend on the state
	starts map[int][2]int
	// How many parts were read
	reads int
}

// The work that explaining takes: each phrase is explained once, and at most this many times part of the text is read.
const tyMaxReads = 1000

// shift: the other dialect reads the last token, as this terminal.
func (r *tyReading) shift(kind int) {
	end := len(r.tokens)
	r.symbols = append(r.symbols, tySpan{kind, end - 1, end, len(r.phrases)})
}

// reduce: the other dialect reads the last n symbols as the nonterminal, before the token at.
func (r *tyReading) reduce(prod int, p *tyProd, at int) {
	base := len(r.symbols) - p.n
	span := tySpan{-p.lhs - 1, at, at, len(r.phrases)}
	if p.n > 0 {
		span.first = r.symbols[base].first
	}
	if !r.d.has(int(r.d.prods[prod][1]), r.chosen) {
		span.upto++
		from := 0
		if base > 0 {
			from = r.symbols[base-1].upto
		}
		r.phrases = append(r.phrases, tyPhrase{prod, span, append([]tySpan(nil), r.symbols[base:]...), from})
	}
	r.symbols = append(r.symbols[:base], span)
}

// notes is what the chosen dialect does not have, at most tyMaxErrors.
func (r *tyReading) notes(state int) []tyNote {
	var notes []tyNote
	// The first one last
	todo := r.read(state, -1, tySpan{0, 0, len(r.tokens) - 1, len(r.phrases)}, 0)
	for i, j := 0, len(todo)-1; i < j; i, j = i+1, j-1 {
		todo[i], todo[j] = todo[j], todo[i]
	}
	// Of each phrase: 1 once it was explained, 2 with a token
	explained := make([]uint8, len(r.phrases))
	for len(todo) > 0 && len(notes) < tyMaxErrors {
		k, at := todo[len(todo)-1].phrase, todo[len(todo)-1].at
		todo = todo[:len(todo)-1]
		// (One that contains it may have it too)
		how := uint8(1)
		if at >= 0 {
			how = 2
		}
		if explained[k] >= how {
			continue
		}
		explained[k] = how
		p := &r.phrases[k]
		if at >= 0 {
			loc := r.loc(p.span)
			if p.span.first <= at && at < p.span.end {
				loc = r.tokens[at].Loc
			}
			r.d.note(r.chosen, &notes, loc, int(r.d.prods[p.prod][0]))
		}
		var inner []tyFound
		from := p.from
		for _, part := range p.parts {
			if part.sym >= 0 {
				r.d.note(r.chosen, &notes, r.loc(part), int(r.d.terms[part.sym]))
			} else if start := r.start(-part.sym - 1); start[0] >= 0 {
				inner = append(inner, r.read(start[0], start[1], part, from)...)
			} else if part.first <= at && at < part.end {
				inner = append(inner, tyFound{part.upto - 1, at})
			} else {
				// The chosen dialect does not have the nonterminal at all. So its productions are not what is missing, but
				// for the one with the token
				inner = append(inner, tyFound{part.upto - 1, -1})
			}
			from = part.upto
		}
		for i := len(inner) - 1; i >= 0; i-- {
			todo = append(todo, inner[i])
		}
	}
	return notes
}

func (r *tyReading) start(nt int) [2]int {
	found, ok := r.starts[nt]
	if !ok {
		found[0] = -1
		for s := range r.t.gotoBase {
			if to, ok := r.t.gotoOk(s, nt); ok {
				found = [2]int{s, to}
				break
			}
		}
		r.starts[nt] = found
	}
	return found
}

func (r *tyReading) loc(s tySpan) Loc {
	start := r.tokens[s.first].Loc.Start
	if s.end > s.first {
		return Loc{start, r.tokens[s.end-1].Loc.End}
	}
	return Loc{start, start}
}

// read reads the tokens of the span as the chosen dialect does, from the state, up to goal (-1: the whole text). Where
// that fails, a phrase of the other dialect is why, which counts as read then. It gives these, each with the token.
// from: the first phrase in the span.
func (r *tyReading) read(state, goal int, span tySpan, from int) (found []tyFound) {
	if r.reads++; r.reads > tyMaxReads {
		return nil
	}
	r.stacks = append(r.stacks[:0], [2]int{state, 0})
	// The stack before each token
	before := make([]int, span.end-span.first+1)
	i := span.first
	for len(found) < tyMaxErrors {
		top, kind := before[i-span.first], r.tokens[i].Kind
		if i < span.end {
			if after := r.take(top, kind, kind); after >= 0 {
				i++
				before[i-span.first] = after
				continue
			}
		} else if goal < 0 && r.take(top, 0, 0) >= 0 || goal >= 0 && r.ends(top, goal, kind) {
			break
		}
		// The innermost phrase with this token, or up to it, that the chosen dialect knows by its name. A token that it
		// does not have must be in the phrase
		unknown := i < span.end && !r.d.has(int(r.d.terms[kind]), r.chosen)
		after, k := -1, from
		for ; k < span.upto; k++ {
			p := r.phrases[k].span
			if p.first > i || p.end < i || p.end == i && unknown {
				continue
			}
			if after = r.take(before[p.first-span.first], p.sym, r.tokens[p.first].Kind); after >= 0 {
				break
			}
		}
		if after < 0 {
			break // only precedences differ
		}
		found = append(found, tyFound{k, i})
		from = k + 1
		i = r.phrases[k].span.end
		before[i-span.first] = after
	}
	return found
}

func (r *tyReading) push(state, below int) int {
	r.stacks = append(r.stacks, [2]int{state, below})
	return len(r.stacks) - 1
}

// take is the stack after the symbol, or -1 if it does not fit. next: the terminal that causes the reductions before a
// nonterminal.
func (r *tyReading) take(top, sym, next int) int {
	for steps := 0; steps < tyTrialSteps && top >= 0; steps++ {
		state := r.stacks[top][0]
		code, ok := r.t.act(state, next)
		if sym < 0 {
			if to, ok := r.t.gotoOk(state, -sym-1); ok {
				return r.push(to, top)
			}
		} else if !ok {
			return -1
		} else if code == -1 {
			return top
		} else if code >= 0 {
			return r.push(code, top)
		}
		top = r.reduced(top, code, ok)
	}
	return -1
}

// ends tells whether what is on the stack is a phrase that leads to the state goal.
func (r *tyReading) ends(top, goal, next int) bool {
	for steps := 0; steps < tyTrialSteps && top >= 0; steps++ {
		s := r.stacks[top]
		if s[0] == goal && s[1] == 0 && top != 0 {
			return true
		}
		code, ok := r.t.act(s[0], next)
		top = r.reduced(top, code, ok)
	}
	return false
}

// reduced is the stack after a reduction: by the code, if it is one, else by the production that the state reduces by
// most often (what follows a phrase may not be possible where it is read here). -1 if there is none, or not on this
// stack.
func (r *tyReading) reduced(top, code int, ok bool) int {
	state := r.stacks[top][0]
	prod := -1
	if ok && code <= -2 {
		prod = -code - 2
	} else {
		for k := range r.t.termNames {
			if c, ok := r.t.act(state, k); ok && c <= -2 {
				prod = int(r.t.actDefault[state])
				break
			}
		}
		if prod < 0 {
			return -1
		}
	}
	p := &r.t.prods[prod]
	for i := 0; i < p.n; i++ {
		if top == 0 {
			return -1
		}
		top = r.stacks[top][1]
	}
	to, ok := r.t.gotoOk(r.stacks[top][0], p.lhs)
	if !ok {
		return -1
	}
	return r.push(to, top)
}

//@fx
// try reads the text as the dialect other from the start state, and notes what the chosen one does not have.
// False if it is an error there too. The actions run, since what a token is may depend on their effects, and an error of
// one is an error.
func (d *tyDialectTables) try(chosen, other, state int, text string, limits tyLimits, x tyCx) ([]tyNote, bool) {
	t, l := d.table(other), d.lexer(other)
	r := &tyReading{d: d, chosen: chosen, t: d.table(chosen), starts: map[int][2]int{}}
	tokens := tyRelex(l, text, x.Externs)
	var cp Checkpoint = tyStart(t, state, x).WithMaxDepth(limits.depth)
	for {
		switch c := cp.(type) {
		case *InputNeeded:
			tok := &tokens[len(r.tokens)]
			if tok.Kind == 1 {
				return nil, false
			}
			r.tokens = append(r.tokens, tyToken{tok.Kind, tok.Loc})
			cp = tyOffer(c.Env, tok)
		case *Shifting:
			kind := c.Before.read - 1
			r.tokens[len(r.tokens)-1].Kind = kind
			r.shift(kind)
			cp = c.Resume()
		case *AboutToReduce:
			at := len(r.tokens)
			if c.Env.lookahead != nil {
				at--
			}
			r.reduce(c.Production, &t.prods[c.Production], at)
			cp = c.Resume()
		case *Accepted:
			return append(r.notes(state), d.noteSkips(chosen, other, text)...), true
		default:
			return nil, false
		}
	}
}

//@plain
//- // try reads the text as the dialect other from the start state, and notes what the chosen one does not have.
//- // False if it is an error there too.
//- func (d *tyDialectTables) try(chosen, other, state int, text string, limits tyLimits, x Externs) ([]tyNote, bool) {
//- 	t, l := d.table(other), d.lexer(other)
//- 	r := &tyReading{d: d, chosen: chosen, t: d.table(chosen), starts: map[int][2]int{}}
//- 	stack := []int{state}
//- 	for at, tok := range tyRelex(l, text, x) {
//- 		if tok.Kind == 1 {
//- 			return nil, false
//- 		}
//- 		r.tokens = append(r.tokens, tyToken{tok.Kind, tok.Loc})
//- 		for {
//- 			code, ok := t.act(stack[len(stack)-1], tok.Kind)
//- 			if !ok {
//- 				return nil, false
//- 			}
//- 			if code == -1 {
//- 				return append(r.notes(state), d.noteSkips(chosen, other, text)...), true
//- 			}
//- 			if code >= 0 {
//- 				stack = append(stack, code)
//- 				r.shift(tok.Kind)
//- 				break
//- 			}
//- 			p := &t.prods[-code-2]
//- 			r.reduce(-code-2, p, at)
//- 			stack = stack[:len(stack)-p.n]
//- 			stack = append(stack, t.gotoOf(stack[len(stack)-1], p.lhs))
//- 		}
//- 	}
//- 	return nil, false
//- }
//-
//@end
// #end
// #if glr-dialects
// try reads the text as the dialect other from the start state, and notes what the chosen one does not have.
// False if it is an error there too. The actions do run: which reading is the best is known only then.
func (d *tyDialectTables) try(chosen, other, state int, text string, limits tyLimits, x Externs) ([]tyNote, bool) {
	var notes []tyNote
	seen := func(token bool, i int, loc Loc) {
		if len(notes) >= tyMaxErrors {
			return
		}
		if token {
			d.note(chosen, &notes, loc, int(d.terms[i]))
		} else {
			d.note(chosen, &notes, loc, int(d.prods[i][0]))
		}
	}
	toks := tyRelex(d.lexer(other), text, x)
	if _, _, errs := tyGlrParse(d.table(other), state, toks, 1, limits.glr, limits.depth, x, seen); len(errs) > 0 {
		return nil, false
	}
	return append(notes, d.noteSkips(chosen, other, text)...), true
}

// #end
// #if dialects
// tyLimits: of a GLR parser, and of the depth of the values (0: the default).
type tyLimits struct{ glr, depth int }

// dialect is the nearest dialect that takes the text, and why the chosen one does not, in the order of the
// text (at most tyMaxErrors): the first with reasons, else the first (only precedences may differ). -1 if there is none.
func (d *tyDialectTables) dialect(chosen, state int, text string, limits tyLimits, x tyCx) (int, []*SyntaxError) {
	first := -1
	for _, other := range d.tries[chosen] {
		notes, ok := d.try(chosen, other, state, text, limits, x)
		if !ok {
			continue
		}
		if len(notes) == 0 {
			if first < 0 {
				first = other
			}
			continue
		}
		sort.SliceStable(notes, func(i, j int) bool { return notes[i].loc.Start.Offset < notes[j].loc.Start.Offset })
		notes = notes[:min(len(notes), tyMaxErrors)]
		var why []*SyntaxError
		for _, n := range notes {
			what, when := d.whens[n.when][0], tyText(d.whens[n.when][1])
			message := ""
			if what == "" {
				message = tyMsg("requires {0}", when)
			} else {
				message = tyMsg("{0} requires {1}", tyText(what), when)
			}
			why = append(why, tyError(n.loc, message, []string{}, ""))
		}
		return other, why
	}
	return first, nil
}

// tyInOrder sorts errors in the order of the text.
func tyInOrder(errs []*SyntaxError) []*SyntaxError {
	sort.SliceStable(errs, func(i, j int) bool { return errs[i].Loc.Start.Offset < errs[j].Loc.Start.Offset })
	return errs
}

// tyRunDialects parses the text as the chosen dialect, by parse. If it is of another one, the errors say so, or
// with a level it is parsed as that, and the reports of that level come with it.
func tyRunDialects(parse func(config int) (any, bool, []*SyntaxError), d *tyDialectTables, chosen, state int, text string, max int, limits tyLimits, x tyCx, lenient Level) (any, bool, []*SyntaxError, []Report) {
	v, ok, errs := parse(chosen)
	// (An error that an action made has no Found)
	var made []*SyntaxError
	for _, e := range errs {
		if e.Found == "" {
			made = append(made, e)
		}
	}
	if len(made) == len(errs) {
		return v, ok, errs, nil
	}
	other, why := d.dialect(chosen, state, text, limits, x)
	if other < 0 || why == nil && lenient == LevelDefault {
		return v, ok, errs, nil
	}
	if lenient == LevelDefault {
		if max <= 0 {
			max = tyMaxErrors
		}
		return v, ok, tyFirst(tyInOrder(append(why, made...)), max), nil
	}
	var first tyReporter
	if lenient != LevelNone {
		if why == nil {
			// It is not known why, but the errors tell where
			for _, e := range errs {
				if e.Found != "" {
					why = append(why, e)
				}
			}
		}
		for _, e := range why {
			first.add(lenient, nil, tySaid(e), e.Loc)
		}
	}
	v, ok, errs = parse(other)
	return v, ok, errs, first.out
}

// #end
// ---------------- Actions for EBNF expansions ----------------

// A list under construction: reversed linked list
type tyBuilder struct {
	head any
	tail *tyBuilder
}

func tyMNone(v []any, l []Loc, loc Loc, x tyCx) any  { return nil }
func tyMFirst(v []any, l []Loc, loc Loc, x tyCx) any { return v[0] }

// tyMPick: the value of symbol i
func tyMPick(i int) tyActionFn {
	return func(v []any, l []Loc, loc Loc, x tyCx) any { return v[i] }
}

func tyMSingle(v []any, l []Loc, loc Loc, x tyCx) any { return &tyBuilder{v[0], nil} }

func tyMCons(li, ei int) tyActionFn {
	return func(v []any, l []Loc, loc Loc, x tyCx) any {
		b, _ := v[li].(*tyBuilder)
		return &tyBuilder{v[ei], b}
	}
}

func tyMFreeze[T any](v []any, l []Loc, loc Loc, x tyCx) any {
	n := 0
	b, _ := v[0].(*tyBuilder)
	for c := b; c != nil; c = c.tail {
		n++
	}
	out := make([]T, n)
	for c := b; c != nil; c = c.tail {
		n--
		out[n] = tyAs[T](c.head)
	}
	return out
}

// ---------------- S-expressions (canonical form for cross-language tests) ----------------

func tySexpStr(s string) string {
	var b strings.Builder
	b.WriteByte('"')
	for _, r := range s {
		switch {
		case r == '"':
			b.WriteString(`\"`)
		case r == '\\':
			b.WriteString(`\\`)
		case r == '\n':
			b.WriteString(`\n`)
		case r == '\t':
			b.WriteString(`\t`)
		case r == '\r':
			b.WriteString(`\r`)
		case r < 0x20 || r == 0x7f:
			b.WriteString(`\u{` + strconv.FormatInt(int64(r), 16) + `}`)
		default:
			b.WriteRune(r)
		}
	}
	b.WriteByte('"')
	return b.String()
}

// tySexpFloat formats a float like Python's repr.
func tySexpFloat(f float64) string {
	switch {
	case math.IsNaN(f):
		return "nan"
	case math.IsInf(f, 1):
		return "inf"
	case math.IsInf(f, -1):
		return "-inf"
	}
	s := strconv.FormatFloat(f, 'e', -1, 64)
	mant, exps, _ := strings.Cut(s, "e")
	exp, _ := strconv.Atoi(exps)
	neg := strings.HasPrefix(mant, "-")
	mant = strings.TrimPrefix(mant, "-")
	digits := strings.Replace(mant, ".", "", 1)
	var out string
	if exp < -4 || exp >= 16 {
		m := digits[:1]
		if len(digits) > 1 {
			m += "." + digits[1:]
		}
		sign := "+"
		if exp < 0 {
			sign = "-"
			exp = -exp
		}
		e := strconv.Itoa(exp)
		if len(e) < 2 {
			e = "0" + e
		}
		out = m + "e" + sign + e
	} else if exp < 0 {
		out = "0." + strings.Repeat("0", -exp-1) + digits
	} else if len(digits) <= exp+1 {
		out = digits + strings.Repeat("0", exp+1-len(digits)) + ".0"
	} else {
		out = digits[:exp+1] + "." + digits[exp+1:]
	}
	if neg {
		out = "-" + out
	}
	return out
}

func tySexpBool(b bool) string {
	if b {
		return "true"
	}
	return "false"
}

func tySexpLoc(l Loc) string {
	return "@" + strconv.Itoa(l.Start.Line) + ":" + strconv.Itoa(l.Start.Col) + "-" + strconv.Itoa(l.End.Line) + ":" + strconv.Itoa(l.End.Col)
}

// tySexp is an S-expression that is being put together: a text, or else what comes before, between and after its
// parts. (Not a string, which would be copied once for each level around it)
type tySexp struct {
	text, sep, end string
	parts          []tySexp
}

func (x tySexp) String() string {
	var b strings.Builder
	type open struct {
		of tySexp
		i  int
	}
	b.WriteString(x.text)
	stack := []open{{x, 0}}
	for len(stack) > 0 {
		o := &stack[len(stack)-1]
		if o.i == len(o.of.parts) {
			b.WriteString(o.of.end)
			stack = stack[:len(stack)-1]
			continue
		}
		if o.i > 0 {
			b.WriteString(o.of.sep)
		}
		p := o.of.parts[o.i]
		o.i++
		b.WriteString(p.text)
		stack = append(stack, open{p, 0})
	}
	return b.String()
}

func tySexpText(s string) tySexp { return tySexp{text: s} }

func tySexpOf(before string, x tySexp, after string) tySexp {
	return tySexp{before, "", after, []tySexp{x}}
}

func tySexpList[T any](xs []T, f func(T) tySexp) tySexp {
	parts := make([]tySexp, len(xs))
	for i, x := range xs {
		parts[i] = f(x)
	}
	return tySexp{"[", " ", "]", parts}
}

func tySexpOptPtr[T any](x *T, f func(T) tySexp) tySexp {
	if x == nil {
		return tySexpText("None")
	}
	return tySexpOf("(Some ", f(*x), ")")
}

// tySexpNode has a space after open if that is not `#(`.
func tySexpNode(open, end string, parts ...tySexp) tySexp {
	if len(parts) > 0 && open != "#(" {
		open += " "
	}
	return tySexp{open, " ", end, parts}
}

func tySexpSyntaxError(e *SyntaxError) tySexp {
	return tySexpNode("{SyntaxError", "}",
		tySexpText(":loc "+tySexpLoc(e.Loc)),
		tySexpText(":message "+tySexpStr(e.Message)),
		tySexpOf(":expected ", tySexpList(e.Expected, func(s string) tySexp { return tySexpText(tySexpStr(s)) }), ""),
		tySexpText(":found "+tySexpStr(e.Found)))
}

// ---------------------------------------------------------------------------
// end of polypact runtime
// ---------------------------------------------------------------------------

// Map is a persistent map (Map<K, V> in the spec): Set and Remove return a new map and leave this
// one unchanged; nil is the empty map. The versions of a map share one Go map: the newest holds it,
// and each older one holds the change that turns it back into that version. Using an older version
// moves the Go map back to it ("rerooting"), so the usual use, where only the newest version is
// used, costs a Go map operation.
type Map[K comparable, V any] struct {
	root map[K]V // the data, in the version that holds it
	key  K       // otherwise: this version is next's with key bound to old (or absent: !had)
	old  V
	had  bool
	next *Map[K, V]
}

func tyMapEmpty[K comparable, V any]() *Map[K, V] { return nil }

func (m *Map[K, V]) data() map[K]V {
	if m.root != nil {
		return m.root
	}
	var path []*Map[K, V]
	n := m
	for n.root == nil {
		path = append(path, n)
		n = n.next
	}
	d := n.root
	for i := len(path) - 1; i >= 0; i-- {
		v := path[i]
		nxt := v.next
		cur, curHad := d[v.key]
		if v.had {
			d[v.key] = v.old
		} else {
			delete(d, v.key)
		}
		nxt.root, nxt.key, nxt.old, nxt.had, nxt.next = nil, v.key, cur, curHad, v
		var zero V
		v.root, v.old, v.next = d, zero, nil
	}
	return d
}

// Get returns the value of k and whether there is one.
func (m *Map[K, V]) Get(k K) (V, bool) {
	if m == nil {
		var zero V
		return zero, false
	}
	v, ok := m.data()[k]
	return v, ok
}

func (m *Map[K, V]) with(k K, v V, remove bool) *Map[K, V] {
	if m == nil {
		if remove {
			return nil
		}
		return &Map[K, V]{root: map[K]V{k: v}}
	}
	d := m.data()
	old, had := d[k]
	if remove {
		if !had {
			return m
		}
		delete(d, k)
	} else {
		d[k] = v
	}
	n := &Map[K, V]{root: d}
	var zero V
	m.root, m.key, m.old, m.had, m.next = nil, k, old, had, n
	if !had {
		m.old = zero
	}
	return n
}

// Set returns the map with k bound to v.
func (m *Map[K, V]) Set(k K, v V) *Map[K, V] { return m.with(k, v, false) }

// Remove returns the map without k.
func (m *Map[K, V]) Remove(k K) *Map[K, V] {
	var zero V
	return m.with(k, zero, true)
}

// Len is the number of entries.
func (m *Map[K, V]) Len() int {
	if m == nil {
		return 0
	}
	return len(m.data())
}

// Keys returns the keys in the order of less.
func (m *Map[K, V]) Keys(less func(a, b K) bool) []K {
	var ks []K
	if m != nil {
		for k := range m.data() {
			ks = append(ks, k)
		}
	}
	sort.Slice(ks, func(i, j int) bool { return less(ks[i], ks[j]) })
	return ks
}

// The value of k in m (an option of a type that can be nil: nil if absent)
func tyMapGetN[K comparable, V any](m *Map[K, V], k K) V {
	v, _ := m.Get(k)
	return v
}

// The value of k in m as an option of another type (a pointer, nil if absent)
func tyMapGetP[K comparable, V any](m *Map[K, V], k K) *V {
	if v, ok := m.Get(k); ok {
		return &v
	}
	return nil
}

func tyLessBool(a, b bool) bool { return !a && b }

func tySexpMap[K comparable, V any](m *Map[K, V], less func(a, b K) bool, sk func(K) tySexp, sv func(V) tySexp) tySexp {
	var parts []tySexp
	for _, k := range m.Keys(less) {
		v, _ := m.Get(k)
		parts = append(parts, tySexp{"(", " ", ")", []tySexp{sk(k), sv(v)}})
	}
	return tySexpNode("(Map", ")", parts...)
}
