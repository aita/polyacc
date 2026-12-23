# The conformance driver of the pyref backend (the driver protocol of docs/IR.md): for each case of
# the cases file, the recovering parse, its errors and reports, the strict parse and the tokens.
import json
import sys

import MODULE as m


class Externs:
    """The externs of the conformance specs (docs/IR.md, "The conformance kit")."""

    def unescape(self, a0):
        out = []
        i = 1
        while i < len(a0) - 1:
            c = a0[i]
            if c != "\\":
                out.append(c)
                i += 1
                continue
            d = a0[i + 1] if i + 1 < len(a0) - 1 else ""
            i += 2
            if d == "n":
                out.append("\n")
            elif d == "t":
                out.append("\t")
            elif d == "r":
                out.append("\r")
            elif d in ('"', "\\"):
                out.append(d)
            else:
                raise m.ActionError("invalid escape sequence")
        return "".join(out)

    def hex(self, a0):
        try:
            return int(a0[2:], 16)
        except ValueError:
            raise m.ActionError("invalid digit found in string") from None

    def mk(self, a0, a1):
        def ctor(name, args):
            for ty, d in enumerate(m.TYPES):
                if d["kind"]["k"] == "Variant":
                    for k, c in enumerate(d["kind"]["ctors"]):
                        if c["name"] == name:
                            return m.Ctor(ty, k, tuple(args), m.NO_LOC)
            raise KeyError(name)

        return ctor("P", [ctor("S", [a0]), ctor("I", [a1])])


X = Externs()


def main():
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    out = []
    with open(sys.argv[1], encoding="utf-8") as f:
        for i, line in enumerate(f):
            c = json.loads(line)
            start, text, config = c["start"], c["input"], c["config"]
            out.append(f"# {i}")
            value, errors, accepted, reports = m.try_parse(start, text, config, X)
            if accepted:
                out.append("accepted")
                out.append("value " + m.to_sexp(value))
            else:
                out.append("rejected")
            for e in errors:
                out.append("error " + m.sexp(e))
            for r in reports:
                d = "-" if r.diagnostic is None else m.to_sexp(r.diagnostic)
                out.append(f"report {r.level} {r.loc.start} {d} {r.message}")
            try:
                out.append("strict ok " + m.to_sexp(m.parse(start, text, config, X)))
            except m.ParseError as e:
                out.append("strict error " + str(e.info))
            out.append("tokens " + " ".join(f"{t.kind}:{t.loc}" for t in m.tokenize(text, config, X)))
    print("\n".join(out))


m.run_deep(main)
