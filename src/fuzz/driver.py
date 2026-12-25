# The driver of `polypact fuzz --target python`: parses each input with the generated module, and prints what
# `polypact::interp::cross_case` prints for the interpreter. Arguments: the module, the inputs (a JSON string on each
# line), and the settings as JSON.
import enum
import importlib.util
import json
import sys

sys.stdout.reconfigure(encoding="utf-8", errors="backslashreplace", newline="\n")
CFG = json.loads(sys.argv[3])
# (By its path, so that a grammar named `Json` or `Enum` does not hide a module of Python)
spec = importlib.util.spec_from_file_location("polypact_fuzzed", sys.argv[1])
m = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = m
spec.loader.exec_module(m)

FEATURES = {}
if CFG["features"]:
    # The number of each value, in the order of the declarations
    default = m.Features()
    values = []
    for name, k in zip(m.Features.__dataclass_fields__, CFG["features"]):
        d = getattr(default, name)
        values.append(list(type(d))[k] if isinstance(d, enum.Enum) else bool(k))
    FEATURES = {"features": m.Features(*values)}
TOKENS = FEATURES if CFG["tokens_vary"] else {}
LOCALES = m.LOCALES if CFG["locales"] else ()
parse = getattr(m, "parse_" + CFG["start"])
# (A GLR parser has no checkpoints)
start = getattr(m, "start_" + CFG["start"], None)


def value(v):
    # `to_sexp` does not know the type. For an option of an option, whose value is a `Some`, it shows one level too many
    # if there is a `None` at the end
    some = getattr(m, "Some", None)
    if some is None or not isinstance(v, some):
        return m.to_sexp(v)
    if v.value is None:
        return "None"
    return f"(Some {value(v.value)})" if isinstance(v.value, some) else m.to_sexp(v)


def in_locales(x):
    for l in LOCALES:
        print(f"in {l} {x.message_in(l)}")


def case(src):
    reports = []
    rep = {"reports": reports} if "reports" in (parse.__kwdefaults__ or {}) else {}
    errors, ok = (), True
    try:
        v = parse(src, **FEATURES, **rep)
    except m.ParseError as e:
        v, ok, errors = e.value, e.has_value, e.errors
    print("accepted" if ok else "rejected")
    if ok:
        print("value " + value(v))
    if ok and CFG["handlers"] and not (errors and CFG["repair"]):
        # The states at the end, from the checkpoint API
        toks = m.tokenize(src, **TOKENS)
        cp = start(**FEATURES)
        while not isinstance(cp, m.Accepted):
            cp = cp.offer(next(toks)) if isinstance(cp, m.InputNeeded) else cp.resume()
        for h, s in zip(CFG["handlers"], cp.states):
            print(f"state {h} " + m.to_sexp(s))
    for e in errors:
        print("error " + m.to_sexp(e))
        in_locales(e)
    for d in reports:
        what = "-" if d.diagnostic is None else m.to_sexp(d.diagnostic)
        print(f"report {d.level} {d.loc.start} {what} {d.message}")
        in_locales(d)
    try:
        print("strict ok " + value(parse(src, max_errors=1, **FEATURES)))
    except m.ParseError as e:
        print("strict error " + str(e))
        in_locales(e)
    if errors and CFG["dialects"]:
        # Once more, going on where another dialect would
        notes = []
        try:
            line = "ok " + value(parse(src, **FEATURES, reports=notes, lenient=m.Level.WARNING))
        except m.ParseError as e:
            line = "error " + str(e)
        if notes:
            print("lenient " + line)
        for d in notes:
            print(f"note {d.level} {d.loc.start} {d.message}")
    skipped = m.SkippedList() if CFG["kept"] else None
    kept = {"skipped": skipped} if CFG["kept"] else {}
    tokens = list(m.tokenize(src, **TOKENS, **kept))
    print("tokens " + " ".join(f"{t.kind}:{t.loc}" for t in tokens))
    if CFG["kept"]:
        for s in skipped:
            print(f"skipped {s.kind}:{s.loc} {m.to_sexp(s.text)}")
        print("around " + " ".join(f"{len(skipped.before(t.loc))},{len(skipped.after(t.loc))}" for t in tokens))
        try:
            parse(src, **FEATURES, skipped=skipped)
            print(f"kept {len(skipped)}")
        except m.ParseError:
            print("kept -")


with open(sys.argv[2], encoding="utf-8") as f:
    for i, line in enumerate(f):
        # (Flushed, so that the input is known if the interpreter of Python dies or never ends)
        print(f"# {i}", flush=True)
        try:
            case(json.loads(line))
        except Exception as e:
            print(f"crash {type(e).__name__}: {e}".replace("\n", " "))
