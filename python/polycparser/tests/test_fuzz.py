"""Mutation fuzzer: whatever the source, the public functions return or raise one of the documented
exceptions, in a reasonable time. A short run with a fixed seed; for a longer one:

    POLYCPARSER_FUZZ_SECONDS=600 POLYCPARSER_FUZZ_SEED=7 python3 test_fuzz.py

It prints each finding (as a Python string that gives the source) and fails if there is any."""

from __future__ import annotations

import ast
import glob
import os
import random
import signal
import sys
import time
import traceback
import typing as t

import polycparser
from polycparser import CSyntaxError, Limits, PreprocessError, c_pp

SECONDS = float(os.environ.get("POLYCPARSER_FUZZ_SECONDS", "0"))
SEED = int(os.environ.get("POLYCPARSER_FUZZ_SEED", "1"))
INPUTS = 2500  # of a run without a time
SLOW = 20  # seconds for one input of at most 4000 characters

# The strings of the other tests are the sources to change
SEEDS: list[str] = []
for path in sorted(glob.glob(os.path.join(os.path.dirname(os.path.abspath(__file__)), "test_*.py"))):
    with open(path, encoding="utf-8") as f:
        for node in ast.walk(ast.parse(f.read())):
            if isinstance(node, ast.Constant) and isinstance(node.value, str) and 3 < len(node.value) < 3000:
                SEEDS.append(node.value)
SEEDS.sort()

TOKENS = [
    "#define ", "#if ", "#elif ", "#else\n", "#endif\n", "#include ", "#embed ", "#line ", "#pragma ", "##", "#",
    "__VA_OPT__(", "__VA_ARGS__", "...", '_Pragma("', "defined", "(", ")", "'\\x{", "'\\u{", "'\\N{", "'\\o{", "'\\777'",
    'R"(', 'R"x(', ')x"', '"', "'", "\\", "\\\n", "\n", "\0", "\ud800", "\udcff", "\u00e9", "\\u00e9", "\\u{110000}",
    "\\N{DIGIT ONE}", "0x", "1e9", "9" * 30, "9223372036854775807", "-1", ",", ";", "{", "}", "[", "]", "__attribute__((",
    "typedef ", "_Generic(", "asm(", "case 1 ... 2:", "/", "%", "<<", "__has_include(", "__has_embed(", "limit(",
    "gnu::offset(", "prefix(", "//", "/*", "*/", "\r", "\ufeff", "%:", "??=", "L'", 'u8"', "\U0010ffff", "\u00b2", "\u20ac",
    '#include "a.h"\n', '#embed "d"\n', '# 1 "x.h" 3\n', "#define F(x, ...) x ## x #x F(__VA_ARGS__)\n", "F(", "__COUNTER__",
    "#pragma push_macro(\"F\")\n", "#assert m(a)\n", "#m(a)", "__TIMESTAMP__", "for (", "struct s {", "goto ", "({",
]
CHARS = [0, 9, 10, 13, 27, 34, 39, 92, 127, 0x85, 0x2028, 0xD7FF, 0xDFFF, 0xFFFF, 0x10FFFF]
FILES: dict[str, str | bytes] = {
    "a.h": "#ifndef A\n#define A 1\nint a;\n#include \"b.h\"\n#endif\n", "b.h": "typedef int T;\n#include \"a.h\"\n#define B(x) x A\n",
    "d": bytes(range(256)),
}
LIMITS = Limits(expansion_tokens=100_000, output_bytes=1 << 20, included_files=1000, source_bytes=1 << 20)


def mutate(rnd: random.Random) -> str:
    s = rnd.choice(SEEDS)
    for _ in range(rnd.randint(1, 6)):
        i, k = rnd.randint(0, len(s)), rnd.random()
        if k < 0.4:
            s = s[:i] + rnd.choice(TOKENS) + s[i:]
        elif k < 0.6:
            s = s[:i] + s[i + rnd.randint(1, 8):]
        elif k < 0.75:
            other = rnd.choice(SEEDS)
            j = rnd.randint(0, len(other))
            s = s[:i] + other[j:j + rnd.randint(1, 60)] + s[i:]
        elif k < 0.9:
            j = min(len(s), i + rnd.randint(1, 20))
            s = s[:j] + s[i:j] * rnd.randint(1, 4) + s[j:]
        else:
            s = s[:i] + chr(rnd.choice(CHARS)) + s[i + 1:]
    return s[:4000]


class Slow(BaseException):
    pass


def slow(*_: object) -> t.NoReturn:
    raise Slow


def run(source: str, std: str, how: int) -> None:
    try:
        if how < 7:
            polycparser.parse(source, std=std, files=FILES, limits=LIMITS, line_directives=how != 0)
        elif how == 7:
            polycparser.preprocess(source, std=std, files=FILES, limits=LIMITS)
        elif how == 8:
            polycparser.parse(source, std=std, preprocess=False)
        else:
            polycparser.parse_directives(source)
    except (CSyntaxError, PreprocessError) as e:
        polycparser.printable(str(e)).encode()
    except c_pp.ParseError:
        assert how == 9


rnd = random.Random(SEED)
findings: dict[tuple[str, str], tuple[str, str, int]] = {}
end = time.monotonic() + SECONDS
count = 0
alarm = hasattr(signal, "setitimer")
if alarm:
    signal.signal(signal.SIGALRM, slow)
while time.monotonic() < end if SECONDS else count < INPUTS:
    count += 1
    source, std, how = mutate(rnd), rnd.choice(["gnu23", "gnu17", "c89", "c11", "gnu89", "c23"]), rnd.randrange(10)
    if alarm:
        signal.setitimer(signal.ITIMER_REAL, SLOW)
    try:
        run(source, std, how)
    except (Exception, Slow) as e:
        frame = traceback.extract_tb(e.__traceback__)[-1]
        key = (type(e).__name__, "" if isinstance(e, Slow) else f"{os.path.basename(frame.filename)}:{frame.lineno}")
        if key not in findings or len(source) < len(findings[key][0]):
            findings[key] = (source, std, how)
    finally:
        if alarm:
            signal.setitimer(signal.ITIMER_REAL, 0)
for key, found in findings.items():
    print(*key, ascii(found), file=sys.stderr)
assert not findings, f"{len(findings)} kinds of undocumented exceptions (seed {SEED}, {count} inputs)"
print(f"test_fuzz: ok ({count} inputs)")
