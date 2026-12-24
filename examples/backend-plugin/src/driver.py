# The conformance driver of the pyref backend (the driver protocol of docs/IR.md): for each case of
# the cases file, the parse, its errors and reports, the parse that stops at the first error and the tokens.
import json
import sys

import MODULE as m


class Externs:
    """The externs of the conformance specs (docs/IR.md, "The conformance kit")."""

    def classify(self, a0):
        if a0 == "bad":
            raise m.ActionError("a bad kind")
        return "kind " + a0

    def unquote(self, a0):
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
        if len(a0) > 17:
            raise m.ActionError("too many digits")
        return int(a0[2:], 16)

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


def init_states():
    """The initial states of the conformance specs' `init` settings (docs/IR.md), by handler."""
    state_types = {h["name"]: h["ty"] for h in m.HANDLERS}
    out = {}
    if "Counter" in state_types:
        out["Counter"] = 100
    if "Scopes" in state_types:
        scope = m.Map().set("x", True).set("T", False)
        out["Scopes"] = m.Rec(state_types["Scopes"]["id"], (m.Lst([m.Map(), scope]), 7))
    if "Seen" in state_types:
        out["Seen"] = m.Map().set("z", True)
    return out


def main():
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    out = []
    with open(sys.argv[1], encoding="utf-8") as f:
        for i, line in enumerate(f):
            c = json.loads(line)
            start, text, config = c["start"], c["input"], c["config"]
            out.append(f"# {i}")
            init = init_states() if c.get("init") else None
            reports, states = [], {}
            accepted, errors = True, []
            try:
                value = m.parse(start, text, config, X, reports=reports, states=init, last_states=states)
            except m.ParseError as e:
                accepted, value, errors = e.has_value, e.value, e.errors
            if accepted:
                out.append("accepted")
                out.append("value " + m.to_sexp(value))
                out += [f"state {h} {m.sexp(v)}" for h, v in states.items()]
            else:
                out.append("rejected")
            for e in errors:
                out.append("error " + m.sexp(e))
                out += [f"in {l} {e.message_in(l)}" for l in m.LOCALES]
            for r in reports:
                d = "-" if r.diagnostic is None else m.to_sexp(r.diagnostic)
                out.append(f"report {r.level} {r.loc.start} {d} {r.message}")
                out += [f"in {l} {r.message_in(l)}" for l in m.LOCALES]
            try:
                out.append("strict ok " + m.to_sexp(m.parse(start, text, config, X, max_errors=1, states=init)))
            except m.ParseError as e:
                out.append("strict error " + str(e))
                out += [f"in {l} {e.message_in(l)}" for l in m.LOCALES]
            if errors:
                notes = []
                try:
                    lenient = "ok " + m.to_sexp(m.parse(start, text, config, X, reports=notes, states=init, lenient="warning"))
                except m.ParseError as e:
                    lenient = "error " + str(e)
                if notes and m.IR["dialects"] is not None:
                    out.append("lenient " + lenient)
                    out += [f"note {r.level} {r.loc.start} {r.message}" for r in notes]
            skipped = []
            tokens = m.tokenize(text, config, X, skipped)
            out.append("tokens " + " ".join(f"{t.kind}:{t.loc}" for t in tokens))
            if m.IR["kept"]:
                for s in skipped:
                    out.append(f"skipped {s.kind}:{s.loc} {m.to_sexp(s.text)}")
                before = lambda t: sum(s.before == t.loc.start.offset for s in skipped)
                after = lambda t: sum(s.after == t.loc.end.offset for s in skipped)
                out.append("around " + " ".join(f"{before(t)},{after(t)}" for t in tokens))
                # (The parser reads the same list of tokens)
                out.append("kept " + ("-" if errors else str(len(skipped))))
    print("\n".join(out))


m.run_deep(main)
