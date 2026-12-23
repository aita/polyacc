"""What keeps polycparser safe with C source that is not trusted: limits on the work and memory a
source can cause, which files it can reach, and text that is safe to print on a terminal.

See "Security" in the README for what is promised."""

from __future__ import annotations

import collections.abc as abc
import contextlib
import dataclasses
import errno
import os
import re
import stat
import sys
import threading
import typing as t

# ---------------------------------------------------------------- Limits


@dataclasses.dataclass(frozen=True)
class Limits:
    """Limits of one preprocessor run; a run that would exceed one stops with an error
    (PreprocessError). None: no limit; Limits.none() has none at all.

    expansion_tokens: tokens made and arguments read by macro expansion. output_bytes: characters
    of the output, and of the tokens and strings that `##`, `#` and `#if` put together on the way.
    included_files: files entered by #include (each time). source_bytes: characters of the main file
    and of the files entered (each time). embed_bytes: bytes taken by #embed. diagnostics: errors;
    warnings after so many are dropped."""

    expansion_tokens: int | None = 10_000_000
    output_bytes: int | None = 64 << 20
    included_files: int | None = 50_000
    source_bytes: int | None = 64 << 20
    embed_bytes: int | None = 4 << 20
    diagnostics: int | None = 10_000

    @classmethod
    def none(cls) -> Limits:
        return cls(**{f.name: None for f in dataclasses.fields(cls)})


# ---------------------------------------------------------------- Files

UNRESTRICTED: t.Final = "unrestricted"
"""The value of include_roots that lets a source read any file."""

IncludeRoots = t.Union[abc.Iterable[str], None]


def default_roots(from_text: bool, dirs: list[str]) -> list[str] | None:
    """The default of include_roots, for source given as text (from_text) or as the path of a file;
    dirs: the include directories of the call and of its compiler. None: no restriction."""
    return dirs if from_text else None


def read_regular(path: str, offset: int = 0, limit: int | None = None, *, follow: bool = True) -> bytes:
    """At most limit bytes of a regular file, from offset; OSError for anything else (a FIFO or a
    device would block or never end). follow: whether path itself may be a symbolic link."""
    if not stat.S_ISREG(os.stat(path).st_mode):
        raise OSError(errno.EINVAL, "Not a regular file", path)
    flags = os.O_RDONLY
    for name in ("O_NONBLOCK", "O_CLOEXEC", "O_NOCTTY", "O_BINARY") + (() if follow else ("O_NOFOLLOW",)):
        flags |= getattr(os, name, 0)
    fd = os.open(path, flags)
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode):  # replaced since
            raise OSError(errno.EINVAL, "Not a regular file", path)
        if offset:
            os.lseek(fd, offset, os.SEEK_SET)
        left = sys.maxsize if limit is None else limit
        # (Files of /proc say that they are empty)
        size = max(st.st_size - offset, 0) + 1
        parts: list[bytes] = []
        while left > 0:
            data = os.read(fd, min(left, size, 1 << 30))
            if not data:
                break
            parts.append(data)
            left -= len(data)
            size = max(size - len(data), 1 << 16)
        return b"".join(parts)
    finally:
        os.close(fd)


class Roots:
    """The directories whose files a source may read."""

    def __init__(self, roots: abc.Iterable[str]) -> None:
        spelled = [os.path.abspath(r) for r in roots if r]
        self.roots = [(s, os.path.realpath(s)) for s in spelled]
        self.above: set[str] = set()  # the directories a root is in
        for _, r in self.roots:
            while (up := os.path.dirname(r)) != r:
                self.above.add(up)
                r = up
        self.real: dict[str, str] = {}  # realpath of the base directories used

    @staticmethod
    def _under(path: str, root: str) -> bool:
        return path == root or path.startswith(root if root.endswith(os.sep) else root + os.sep)

    def inside(self, path: str) -> bool:
        return any(self._under(path, r) for _, r in self.roots)

    @staticmethod
    def _parts(path: str) -> list[str]:
        return (path.replace(os.altsep, os.sep) if os.altsep else path).split(os.sep)

    def locate(self, base: str, name: str) -> str | None:
        """The real path of the regular file base/name if it is under a root. None if not, or if
        there is no such file. base is a directory that the caller named or a file was found in.

        The path is followed one component at a time and given up as soon as it goes down outside
        the roots, before looking at the file system there: so the result does not depend on what
        exists outside (`#include "../../secret/../inc/a.h"` would tell whether secret does)."""
        if "\0" in name:
            return None
        rest = name
        if os.path.isabs(name):
            for spelled, real in self.roots:
                if self._under(name, spelled):
                    cur, rest = real, name[len(spelled):]
                    break
            else:
                drive, rest = os.path.splitdrive(name)
                cur = drive + os.sep
        else:
            cur = self.real.get(base) or self.real.setdefault(base, os.path.realpath(base))
        todo = self._parts(rest)[::-1]
        links = 0
        while todo:
            part = todo.pop()
            if part in ("", "."):
                continue
            if part == "..":
                cur = os.path.dirname(cur)
                continue
            path = os.path.join(cur, part)
            inside = self.inside(path)
            if not inside and path not in self.above:
                return None
            try:
                mode = os.lstat(path).st_mode
                if stat.S_ISLNK(mode):
                    links += 1
                    if links > 40:
                        return None
                    drive, target = os.path.splitdrive(os.readlink(path))
                    if target.startswith(os.sep):
                        cur = (drive or os.path.splitdrive(cur)[0]) + os.sep
                    todo.extend(self._parts(target)[::-1])
                    continue
            except (OSError, ValueError):
                return None
            if not todo:
                return path if inside and stat.S_ISREG(mode) else None
            if not stat.S_ISDIR(mode):
                return None
            cur = path
        return None


# ---------------------------------------------------------------- Printing

# Control characters (C0, DEL, C1), bidirectional and other invisible formatting characters, line
# and paragraph separators, surrogates, and characters that no terminal has a glyph for
_UNPRINTABLE = re.compile(
    "[\x00-\x1f\x7f-\x9f\xad\u061c\u070f\u180e\u200b-\u200f\u2028-\u202e\u2060-\u206f\ud800-\udfff"
    "\ufeff\ufff9-\uffff\U0001d173-\U0001d17a\U000e0000-\U000e0fff\U000f0000-\U0010ffff]")


def printable(text: str) -> str:
    """text for a terminal, on one line: control, bidirectional and invisible characters are written
    as escapes (`\\x1b`, `\\u202e`), so that text from a source cannot move the cursor, change
    colours or reorder the line. The strings of the API (messages, file names) are raw."""
    return _UNPRINTABLE.sub(lambda m: ascii(m.group())[1:-1], text)


# ---------------------------------------------------------------- Recursion

_lock = threading.Lock()
_wanted: list[int] = []  # the limits of the blocks running now, in all threads
_original = 0


# For functions that recurse as deep as the AST. From Python 3.11 on, calls between Python functions take
# no C stack, so the limit only bounds memory (about 1 KB per frame), as the AST does
AST_DEPTH: t.Final = 10_000_000 if sys.version_info >= (3, 11) else 200_000


@contextlib.contextmanager
def recursion_limit(n: int) -> abc.Iterator[None]:
    """Run a block with a recursion limit of at least n. The limit belongs to the process, so it is
    restored when no thread needs it any more."""
    global _original
    with _lock:
        if not _wanted:
            _original = sys.getrecursionlimit()
        _wanted.append(n)
        sys.setrecursionlimit(max(_original, *_wanted))
    try:
        yield
    finally:
        with _lock:
            _wanted.remove(n)
            sys.setrecursionlimit(max([_original, *_wanted]))
