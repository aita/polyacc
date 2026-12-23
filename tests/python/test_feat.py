"""Runtime tests for the parser generated from feat.polyacc."""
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
try:
    xs._items = ()  # type: ignore[misc]
    raise AssertionError("FrozenList must be immutable")
except AttributeError:
    pass
assert hash(L(FrozenList([I(1)]))) == hash(L(FrozenList([I(1)])))
assert {one("[1 2]"): "ok"}[L(FrozenList([I(1), I(2)]))] == "ok"

# Public type names
assert Kind.KInt.name == "KInt" and isinstance(Kind.KStr, Kind)
assert U(()) == U(())
print("feat: ok")
