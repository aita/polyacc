"""Runtime tests for the parser generated from feat.polypact."""
import feat
from feat import B, Bad, F, FrozenList, I, Kind, L, P, ParseError, S, U, to_sexp


class Ext:
    def hex(self, a0: str) -> int:
        return int(a0, 16)

    def mk(self, a0: str, a1: int) -> feat.V:
        return feat.P(feat.S(a0), feat.I(a1))


X = Ext()


def one(src: str) -> feat.V:
    return feat.parse_one(src, X)


def sx(src: str) -> str:
    return to_sexp(one(src))


def err(src: str) -> ParseError:
    try:
        one(src)
    except ParseError as e:
        return e
    raise AssertionError(f"expected ParseError for {src!r}")


# Literals and conversions
assert one("42") == I(42)
assert one("0x1f") == I(31)
assert one("1.5") == F(1.5)
assert one("yes") == B(True) and one("no") == B(False)
assert one("abc") == S("abc")
# Tuples, lists, option
assert sx("(1, x)") == '(P (I 1) (S "x"))', sx("(1, x)")
assert sx("[1 2 [3]]") == "(L [(I 1) (I 2) (L [(I 3)])])"
assert sx("[]") == "(L [])"
assert sx("opt a 5") == '(R :k KInt :items [] :tag (Some "5") :at @1:5-1:6)', sx("opt a 5")
assert sx("opt a") == "(R :k KInt :items [] :tag None :at @1:5-1:6)"
assert sx("count()") == "(I 0)" and sx("count(1, 2, 3)") == "(I 3)"
# match
assert one("pair 12 34") == I(1234)
assert sx("pair [1] [2 3]") == "(L [(I 1) (I 2) (I 3)])"
assert sx("pair [1] []") == "(P (L []) (L [(I 1)]))"
assert sx("pair a b") == '(P (S "b") (S "a"))'
assert sx("rev [1 2 3]") == "(L [(I 3) (I 2) (I 1)])"
# Records and let
assert sx("info x 0") == '(S "x")'
assert sx("info x 3") == '(P (S "x") (I 3))'
assert one("eq a a") == B(True) and one("eq a b") == B(False)
# String ++, let { ... }, positional record construction
assert sx("cat ab cd") == '(S "ab-cd")'
assert sx("pos ab 3") == '(S "ab3")'
# Or-patterns and as-patterns
assert one("alt 0") == B(True) and one("alt 1") == B(True) and one("alt 2") == I(2)
assert one("alt x") == B(False) and one("alt yes") == B(False) and one("alt z") == S("z")
assert one("alt (5, a)") == I(5) and one("alt (a, 6)") == I(6) and one("alt (7, 8)") == I(7)
assert sx("alt [1]") == "(P (L [(I 1)]) (L [(I 1)]))" and sx("alt []") == "(L [])"
assert sx("alt opt a") == "(U ())" and sx("alt ! 1") == "(U ())"
# error with a computed message
assert sx("why ok") == '(S "ok")'
e = err("why no")
assert e.message == "bad word no!" and str(e.loc) == "1:1-1:7", (e.message, e.loc)
# extern
assert sx("~ k") == '(P (S "k") (I 7))'
# unit and $loc
assert sx("  @") == "(R :k KStr :items [(U ()) (I 1)] :tag None :at @1:3-1:4)"
# #[inline]
assert sx("? 1") == '(P (S "q") (I 1))' and sx("# 1") == '(P (S "h") (I 1))'
# No automatic loc when the user has a loc field
b = one("! [1\n 2]")
assert isinstance(b, Bad) and str(b.loc) == "1:3-2:4", b.loc
# Automatic loc is ignored in comparisons
assert one("1") == one("  1") and one("  1").loc != one("1").loc
assert str(one("x").loc) == "1:1-1:2"

# Errors
e = err("boom")
assert e.message == "boom!" and str(e.loc) == "1:1-1:5", (e.message, e.loc)
e = err("big zz")
assert e.message.startswith("parse_int: "), e.message
assert one("big ok") == I(1)
e = err("99999999999999999999")
assert "out of range" in e.message and str(e.loc) == "1:1-1:21", (e.message, e.loc)
e = err("(1 2)")
assert e.found == "N" and '","' in e.expected, (e.found, e.expected)
e = err("[1 2")
assert e.found == "end of input" and '"]"' in e.expected
e = err("1 %")
assert "unexpected character" in e.message and str(e.loc) == "1:3-1:4"
e = err("\n  é")
assert str(e.loc.start) == "2:3", e.loc

# Multiple start symbols
assert feat.parse_top("1, 2 , x", X) == FrozenList([I(1), I(2), S("x")])
# Skipping comments
assert feat.parse_top("1 -- comment\n, 2", X) == FrozenList([I(1), I(2)])

# FrozenList
xs = FrozenList([1, 2, 3])
assert xs == FrozenList((1, 2, 3)) and xs != (1, 2, 3) and xs != [1, 2, 3]
assert hash(xs) == hash(FrozenList([1, 2, 3]))
assert xs[1:] == FrozenList([2, 3]) and isinstance(xs[1:], FrozenList)
assert xs + FrozenList([4]) == FrozenList([1, 2, 3, 4])
assert xs.prepend(0) == FrozenList([0, 1, 2, 3])
assert repr(xs) == "FrozenList([1, 2, 3])"
# A tail shares the elements of its list (matching `[x, ..rest]` down a list is linear)
ys = FrozenList(range(10))
t = ys[3:]
assert t._items is ys._items and t[3:]._items is ys._items
assert t == FrozenList([3, 4, 5, 6, 7, 8, 9]) and t != ys and len(t) == 7 and hash(t) == hash(FrozenList(range(3, 10)))
assert t[0] == 3 and t[6] == 9 and t[-1] == 9 and t[-7] == 3
for bad in (7, -8):
    try:
        t[bad]
        raise AssertionError(f"index {bad} must be out of range")
    except IndexError:
        pass
assert list(t) == [3, 4, 5, 6, 7, 8, 9] and list(reversed(t)) == [9, 8, 7, 6, 5, 4, 3]
assert 3 in t and 2 not in t and t.index(5) == 2 and t.count(2) == 0
assert t[1:3] == FrozenList([4, 5]) and t[::2] == FrozenList([3, 5, 7, 9]) and t[-2:] == FrozenList([8, 9])
assert t[7:] == FrozenList() and t[100:] == FrozenList() and len(t[100:]) == 0 and list(t[7:]) == []
assert t + FrozenList([10]) == FrozenList(range(3, 11)) and t.prepend(2) == FrozenList(range(2, 10))
assert repr(t) == "FrozenList([3, 4, 5, 6, 7, 8, 9])"
import pickle
assert pickle.loads(pickle.dumps(t)) == t
big = "drop [" + "0 " * 20000 + "5 0]"
assert one(big) == L(FrozenList([I(5), I(0)]))
try:
    xs._items = ()  # type: ignore[misc]
    raise AssertionError("FrozenList must be immutable")
except AttributeError:
    pass
# prepend shares the list: constant time, and tails walk the cells
c = FrozenList([3, 4, 5])[1:].prepend(3).prepend(2).prepend(1)
assert len(c) == 5 and c[0] == 1 and c[3] == 4 and c[-1] == 5 and list(c) == [1, 2, 3, 4, 5]
assert c[1:] == FrozenList([2, 3, 4, 5]) and c[4:] == FrozenList([5]) and c[9:] == FrozenList() and c[0:] is c
assert c[1:3] == FrozenList([2, 3]) and c[::2] == FrozenList([1, 3, 5]) and list(reversed(c)) == [5, 4, 3, 2, 1]
assert c == FrozenList([1, 2, 3, 4, 5]) and FrozenList([1, 2, 3, 4, 5]) == c and hash(c) == hash(FrozenList([1, 2, 3, 4, 5]))
assert repr(c) == "FrozenList([1, 2, 3, 4, 5])" and 4 in c and c + c[3:] == FrozenList([1, 2, 3, 4, 5, 4, 5])
assert pickle.loads(pickle.dumps(c)) == c and c[2:].prepend(0) == FrozenList([0, 3, 4, 5]) and c.index(3) == 2
try:
    c[5]
    raise AssertionError("index out of range")
except IndexError:
    pass
try:
    c._head = 0  # type: ignore[misc]
    raise AssertionError("FrozenList must be immutable")
except AttributeError:
    pass
deep = FrozenList[int]()
for k in range(200000):
    deep = deep.prepend(k)
assert len(deep) == 200000 and deep[0] == 199999 and deep[199999] == 0 and sum(deep) == sum(range(200000))
assert deep[100000:][0] == 99999 and len(deep[100000:]) == 100000 and deep == FrozenList(range(199999, -1, -1))
# ... and indexes walk them, but not again and again: a loop over the indexes is linear, whole or down the tails
import time
begin = time.process_time()
assert [deep[k] for k in range(len(deep))] == list(range(199999, -1, -1))
deep = FrozenList(range(100000)).prepend(-1)
for k in range(100000):
    deep = deep.prepend(k)
assert sum(deep[k:][0] for k in range(len(deep))) == 2 * sum(range(100000)) - 1
while len(deep) > 100020:  # element 20 of every tail
    assert deep[20] == len(deep) - 100001 - 21 or len(deep) < 100022
    deep = deep[1:]
stack = deep
for k in range(100000):  # a scope stack: the top replaced again and again
    stack = stack[1:].prepend(k)
assert stack[0] == 99999 and stack[1:] == deep[1:]
assert time.process_time() - begin < 20, "quadratic"
mixed = FrozenList([5, 6, 7])[1:]
for k in range(30):
    mixed = mixed.prepend(k)
want = [*range(29, -1, -1), 6, 7]
for k in range(-32, 32):
    assert mixed[k] == want[k] and list(mixed[k:]) == want[k:]
assert list(mixed[10**30:]) == [] and mixed[True] == 28
assert hash(L(FrozenList([I(1)]))) == hash(L(FrozenList([I(1)])))
assert {one("[1 2]"): "ok"}[L(FrozenList([I(1), I(2)]))] == "ok"

# Patterns accept subclasses of the constructor classes
class MyI(I):
    pass


class MyP(P):
    pass


class SubExt(Ext):
    def mk(self, a0: str, a1: int) -> feat.V:
        return MyI(a1) if a0 == "i" else MyP(S(a0), MyI(a1))


assert feat.parse_one("pair ~i ~i", SubExt()) == I(77)
assert feat.parse_one("pair ~i ~x", SubExt()) == P(MyP(S("x"), MyI(7)), MyI(7))

# Surrogates (undecodable bytes read with surrogateescape), which UTF-8 cannot encode: to the lexer they are
# U+FFFD, three bytes and one column, and the text of tokens keeps them
toks = [(feat.TokenKind(t.kind).name, t.text, t.loc.start.offset, t.loc.start.col) for t in feat.tokenize("ab \udcff\ud800 c -- \udc80", X)]
assert toks == [("W", "ab", 0, 1), ("ERROR", "\udcff", 3, 4), ("ERROR", "\ud800", 6, 5), ("W", "c", 10, 7), ("EOF", "", 18, 13)], toks
assert err("\udcff").message == "unexpected character '\\udcff'", err("\udcff").message

# Public type names
assert Kind.KInt.name == "KInt" and isinstance(Kind.KStr, Kind)
assert U(()) == U(())
print("feat: ok")
