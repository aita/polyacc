"""Classes written by hand, for host.types."""

from __future__ import annotations

from collections.abc import Sequence
from dataclasses import dataclass
from typing import NamedTuple, TypeAlias

import host_stmts


class Span(NamedTuple):
    line: int
    col: int
    end_line: int
    end_col: int


@dataclass(frozen=True)
class IntLit:
    value: int


@dataclass(frozen=True)
class StrLit:
    value: str


@dataclass(frozen=True)
class NullLit:
    pass


Literal: TypeAlias = IntLit | StrLit | NullLit


@dataclass
class Expr:
    pass


@dataclass
class Const(Expr):
    value: Literal
    span: Span


# Not a dataclass, and with the fields in another order than in the spec
class Name(Expr):
    __slots__ = ("span", "id")

    def __init__(self, span: Span, id: str) -> None:
        self.span = span
        self.id = id


class Binary(Expr):
    def __init__(self, *, lhs: Expr, op: host_stmts.Sign, rhs: Expr, span: Span) -> None:
        self.lhs, self.op, self.rhs, self.span = lhs, op, rhs, span


@dataclass
class Call(Expr):
    func: Expr
    args: Sequence[Arg]
    span: Span


class Arg(NamedTuple):
    value: Expr
    name: str | None
    where: Span
