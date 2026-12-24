@_dc.dataclass(frozen=True, slots=True)
class Some(_t.Generic[_V]):
    """A value of an option in which None is a value too, as in ``Option<Option<T>>``: such an option is
    ``Some(x)`` or None. (Other options are the value itself or None.)"""

    value: _V


def _map_some(m: Map[_K, _V], k: _K) -> Some[_V] | None:
    """m.get(k), where None can be a value of the map."""
    v: _t.Any = m._root().get(k, _MISSING)
    return None if v is _MISSING else Some(v)
