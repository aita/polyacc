import importlib
import sys
import time

growth = importlib.import_module(sys.argv[2])


def text(f: list[str], n: int) -> str:
    def piece(k: int, i: int) -> str:
        return f[4 + k].replace("@", str(i)).replace("~", "\n")

    return "".join(piece(k, i) for k in range(5) for i in range(n if k % 2 else 1))


def cost(f: list[str], n: int) -> float:
    s = text(f, n)
    t = time.process_time()
    errors, value = (), None
    try:
        value = getattr(growth, "parse_" + f[1])(s, max_errors=sys.maxsize, max_depth=sys.maxsize)
    except growth.ParseError as e:
        errors, value = e.errors, e.value
    if f[1] == "items" and f[2] == "1":
        for e in errors:
            str(e)
        if value is not None:
            growth.to_sexp(value)
    return time.process_time() - t


for line in open(sys.argv[1], encoding="utf-8"):
    f = line.rstrip("\n").split("\t")
    n = int(f[9])
    while (one := cost(f, n)) < 0.005 and n < int(f[3]):
        n *= 2
    print(f[0], n, one, cost(f, 8 * n), sep="\t", flush=True)
