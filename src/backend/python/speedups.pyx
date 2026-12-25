@HEADER@
# cython: language_level=3, boundscheck=False, wraparound=False, initializedcheck=False, infer_types=False, auto_pickle=False, binding=False, emit_code_comments=False, warn.unreachable=False
"""The compiled half of the @MODULE@ parser.

`polypact build --target python --cython` writes this file beside @MODULE@.py. Built into an extension
module in the same directory (for example `cythonize -i @EXTENSION@.pyx`), it replaces that module's
AST classes, FrozenList, lexer, parsing loop, actions and functions, with the same API and the same
results. Without it the module runs as plain Python.
"""

from cpython.mem cimport PyMem_Calloc, PyMem_Free, PyMem_Malloc, PyMem_Realloc
from cpython.object cimport PyObject, PyTypeObject
from cpython.ref cimport Py_INCREF, Py_XDECREF
cimport cython

# Checked by the module against its own, so that a build from another version is not used
ABI = "@ABI@"


# ---------------- Values ----------------
#
# Untracking the values a parse builds.
#
# CPython's collector visits every tracked container again and again while a parse allocates, though
# nothing a parse builds is garbage: with the C grammar that took half of the time. The collector
# exists to free reference cycles, so an object that can never be part of one need not be tracked.
#
# The values the parser builds are immutable and built bottom-up: when an object is made, everything it
# refers to exists already, so it can only refer to older objects. A cycle through such an object needs
# an older object that is made to refer to it later, that is, a mutable object, and those only come from
# the user's externs. So an object made here is left untracked ("settled") if and only if
#   - its type is one the parser owns (tuples, Pos, Loc, FrozenList, SyntaxErrorInfo and the grammar's
#     classes, except the classes that can hold what an extern returns: ty_class.closed is 0), and
#   - everything it refers to is not a container (str, int, ...), or is an enum member (TY_LEAF; they
#     live as long as the module), or is settled itself.
# By induction all that is reachable from a settled object is immutable and older than it, so it is in
# no cycle. An untracked dict (CPython leaves dicts of plain values untracked until a container is stored
# in them) or any other foreign container is mutable, so it does not count as settled.
#
# Untracking is also harmless to the objects that stay tracked. The collector frees a tracked object only
# if all references to it come from other tracked objects that are themselves unreachable. A reference from
# an untracked object is not among those, so it can only keep an object alive, never free one too early
# (and settled objects refer to no tracked one except enum members). An untracked object that a garbage
# cycle refers to is freed by its reference count when the cycle is cleared.
#
# Objects that externs made are never untracked: actions that handle such values run with ty_act.settle
# off, and then track all they make.
cdef extern from *:
    """
    #include <structmember.h>

    /* How the action of a production runs (ty_prod_kind) */
    enum { TY_UNIT, TY_NONE, TY_PICK, TY_EMPTY, TY_FREEZE, TY_CONS, TY_CODE, TY_FUNC };
    /* Operations of ty_run */
    enum { TY_RETURN, TY_SLOT, TY_CONST, TY_LOC, TY_SYM_LOC, TY_RANGE, TY_LOAD, TY_NODE, TY_TUPLE, TY_LIST, TY_PREPEND, TY_APPEND, TY_REVERSE };
    /* A class of nodes: how many fields it has, how many take part in ==, hash and repr (all but an
       automatic location, the last one), and whether it cannot hold an object of an extern */
    typedef struct { PyTypeObject *type; int fields, shown, closed; } ty_class;

@TABLES@
    enum { TY_FOREIGN, TY_LEAF, TY_OWNED };
    /* Kinds of types: a hash table with open addressing, keyed by the type's address. cls: the index
       in ty_classes, or -1 */
    typedef struct { PyTypeObject *type; int kind, cls; } ty_slot;
    static ty_slot *ty_types;
    static size_t ty_types_mask;

    static PyTypeObject *ty_Loc, *ty_List;

    /* The struct of FrozenList below (its layout is checked at import), in one of two forms:
       - flat, with head NULL: the elements are items[off:], items being a tuple that tails share;
       - a cell, as prepend makes it in constant time: head, then the elements of items, a FrozenList. off is
         the number of elements, and hash how many cells indexing has walked from here.
       Patterns, length and tails work on cells; what needs a tuple makes the cell flat (ty_flatten). */
    typedef struct { PyObject_HEAD PyObject *items; Py_ssize_t off; Py_hash_t hash; PyObject *head; } ty_list;

    /* A position, and the struct of Loc below (its layout is checked at import) */
    typedef struct { long long offset; int line, col; } ty_pos;
    typedef struct { PyObject_HEAD ty_pos start, end; } ty_loc;

    /* A symbol on the parser's stack: the LR state it was entered in, its value, and its location: its
       start and end, and the Loc of both once something needed it (or NULL) */
    typedef struct { PyObject *value, *loc; ty_pos start, end; int state, nested; } ty_entry;

    /* The reduction an action runs for: the n symbols of the right-hand side, the location (loc is made
       when needed), the externs, whether values can be settled, and how deep functions have recursed */
    typedef struct { ty_entry *rhs; int n, settle, depth; ty_pos start, end; PyObject *loc, *externs; } ty_act;

    /* How deep the value of production p is nested, whose symbols are in rhs */
    static CYTHON_INLINE int ty_nested(int p, const ty_entry *rhs) {
        const int *x = ty_nesting + ty_prod_nesting[p];
        int nested = 0;
        if (x == ty_nesting) return ty_prod_len[p] == 1 ? rhs[0].nested : 0;
        for (int k = 1; k <= x[0]; k++)
            if (rhs[x[k]].nested > nested) nested = rhs[x[k]].nested;
        return nested + x[-1];
    }

    static CYTHON_INLINE ty_slot *ty_find(PyTypeObject *tp) {
        size_t i = ((size_t)tp >> 4) & ty_types_mask;
        while (ty_types[i].type && ty_types[i].type != tp) i = (i + 1) & ty_types_mask;
        return &ty_types[i];
    }

    /* The fields of a node: every class of the grammar holds only objects (checked at import) */
    #define TY_FIELDS(o) ((PyObject **)((char *)(o) + sizeof(PyObject)))

    static int ty_settle(PyObject *o, int depth);
    typedef struct { PyTypeObject *parent; int depth; } ty_visit_arg;

    /* Whether an object that refers to o must be tracked */
    static CYTHON_INLINE int ty_unsettled(PyObject *o, int depth) {
        PyTypeObject *tp = Py_TYPE(o);
        if (!PyType_IS_GC(tp)) return 0;
        if (tp != &PyTuple_Type) {
            int kind = ty_find(tp)->kind;
            if (kind != TY_OWNED) return kind == TY_FOREIGN;
        }
        /* What this module made is settled if it can be. Something still tracked was made in Python (the
           Python version of a function that recursed too deep), or refers to an object of an extern */
        return PyObject_GC_IsTracked(o) && ty_settle(o, depth);
    }

    static int ty_visit(PyObject *o, void *arg) {
        ty_visit_arg *a = (ty_visit_arg *)arg;
        return o != (PyObject *)a->parent && ty_unsettled(o, a->depth);
    }

    /* Untrack o, a tracked object of an owned type, and the owned objects below it; 1 if that is not
       possible. The depth is limited: what refers to a foreign object is searched again for each object
       that refers to it. */
    static int ty_settle(PyObject *o, int depth) {
        ty_visit_arg a;
        a.parent = Py_TYPE(o);
        a.depth = depth + 1;
        if (depth >= 4 || Py_TYPE(o)->tp_traverse(o, ty_visit, &a)) return 1;
        PyObject_GC_UnTrack(o);
        return 0;
    }

    /* The functions below that make an object take over the references to its parts, also on failure */

    static CYTHON_INLINE PyObject *ty_new_loc(ty_pos start, ty_pos end) {
        ty_loc *o = PyObject_New(ty_loc, ty_Loc);
        if (!o) return NULL;
        o->start = start;
        o->end = end;
        return (PyObject *)o;
    }

    static PyObject *ty_tuple(int n, PyObject **parts, int settle) {
        PyObject *o;
        int i;
        if (n == 0) return PyTuple_New(0);
        for (i = 0; settle && i < n; i++) settle = !ty_unsettled(parts[i], 1);
        o = PyTuple_New(n);
        if (!o) {
            for (i = 0; i < n; i++) Py_DECREF(parts[i]);
            return NULL;
        }
        for (i = 0; i < n; i++) PyTuple_SET_ITEM(o, i, parts[i]);
        if (settle) PyObject_GC_UnTrack(o);
        else if (!PyObject_GC_IsTracked(o)) PyObject_GC_Track(o);
        return o;
    }

    /* The one list without elements that actions give (it refers to nothing that is tracked) */
    static PyObject *ty_no_items;

    /* A list of items[off:], which must be untracked only if settled */
    static PyObject *ty_new_list(PyObject *items, Py_ssize_t off, int settle) {
        ty_list *o;
        if (!items) return NULL;
        if (PyTuple_GET_SIZE(items) == off && ty_no_items) {
            Py_DECREF(items);
            Py_INCREF(ty_no_items);
            return ty_no_items;
        }
        o = PyObject_GC_New(ty_list, ty_List);
        if (!o) {
            Py_DECREF(items);
            return NULL;
        }
        o->items = items;
        o->off = off;
        o->hash = -1;
        o->head = NULL;
        if (!settle || (PyObject_GC_IsTracked(items) && PyTuple_GET_SIZE(items))) PyObject_GC_Track((PyObject *)o);
        return (PyObject *)o;
    }

    /* The list of a new tuple */
    static PyObject *ty_list_of(PyObject *items, int settle) {
        if (items && (!settle || ty_settle(items, 1)) && !PyObject_GC_IsTracked(items) && PyTuple_GET_SIZE(items)) PyObject_GC_Track(items);
        return ty_new_list(items, 0, settle);
    }

    /* A node of class c, with all its fields */
    static PyObject *ty_node(int c, PyObject **fields, int settle) {
        const ty_class *k = &ty_classes[c];
        int i;
        PyObject *o = PyObject_GC_New(PyObject, k->type);
        if (!o) {
            for (i = 0; i < k->fields; i++) Py_DECREF(fields[i]);
            return NULL;
        }
        for (i = 0; i < k->fields; i++) TY_FIELDS(o)[i] = fields[i];
        settle = settle && k->closed;
        for (i = 0; settle && i < k->fields; i++) settle = !ty_unsettled(fields[i], 1);
        if (!settle) PyObject_GC_Track(o);
        return o;
    }

    static CYTHON_INLINE Py_ssize_t ty_len(PyObject *o) {
        ty_list *l = (ty_list *)o;
        return l->head ? l->off : PyTuple_GET_SIZE(l->items) - l->off;
    }

    /* Head before the list tail */
    static PyObject *ty_cons(PyObject *head, PyObject *tail, int settle) {
        ty_list *o = PyObject_GC_New(ty_list, ty_List);
        if (!o) return NULL;
        Py_INCREF(head);
        Py_INCREF(tail);
        o->items = tail;
        o->off = ty_len(tail) + 1;
        o->hash = 0;
        o->head = head;
        if (!settle || ty_unsettled(head, 1) || ty_unsettled(tail, 1)) PyObject_GC_Track((PyObject *)o);
        return (PyObject *)o;
    }

    /* Store new references to the elements of a list from `to` on, in steps of 1 or -1 */
    static void ty_copy(PyObject *o, PyObject **to, int step) {
        ty_list *l = (ty_list *)o;
        Py_ssize_t i, n;
        for (; l->head; l = (ty_list *)l->items, to += step) {
            Py_INCREF(l->head);
            *to = l->head;
        }
        n = PyTuple_GET_SIZE(l->items);
        for (i = l->off; i < n; i++, to += step) {
            *to = PyTuple_GET_ITEM(l->items, i);
            Py_INCREF(*to);
        }
    }

    /* Make a cell flat (-1 on failure) */
    static int ty_flatten(PyObject *o) {
        ty_list *l = (ty_list *)o;
        PyObject *t, *head = l->head, *tail = l->items;
        if (!head) return 0;
        t = PyTuple_New(l->off);
        if (!t) return -1;
        ty_copy(o, &PyTuple_GET_ITEM(t, 0), 1);
        /* An untracked cell and what it refers to cannot be part of a cycle, so neither can the tuple */
        if (!PyObject_GC_IsTracked(o)) PyObject_GC_UnTrack(t);
        l->items = t;
        l->off = 0;
        l->hash = -1;
        l->head = NULL;
        Py_DECREF(head);
        Py_DECREF(tail);
        return 0;
    }

    /* Before walking k cells of a list: make it flat instead if indexing has walked as many as it has
       elements, so that a loop over the indexes takes linear time (-1 on failure) */
    static CYTHON_INLINE int ty_walk(PyObject *o, Py_ssize_t k) {
        ty_list *l = (ty_list *)o;
        if (!l->head || k <= 8) return 0;
        l->hash += k;
        return l->hash > l->off ? ty_flatten(o) : 0;
    }

    /* Element i, which must exist (NULL on failure) */
    static CYTHON_INLINE PyObject *ty_at(PyObject *o, Py_ssize_t i) {
        ty_list *l = (ty_list *)o;
        PyObject *x;
        if (ty_walk(o, i) < 0) return NULL;
        for (; l->head && i; i--) l = (ty_list *)l->items;
        x = l->head ? l->head : PyTuple_GET_ITEM(l->items, l->off + i);
        Py_INCREF(x);
        return x;
    }

    /* The list without its first k elements, which shares the rest */
    static PyObject *ty_rest(PyObject *o, Py_ssize_t k, int settle) {
        ty_list *l = (ty_list *)o;
        Py_ssize_t n;
        if (ty_walk(o, k) < 0) return NULL;
        for (; l->head && k; k--) l = (ty_list *)l->items;
        if (!k && Py_TYPE(l) == ty_List) {
            Py_INCREF(l);
            return (PyObject *)l;
        }
        n = PyTuple_GET_SIZE(l->items) - l->off;
        Py_INCREF(l->items);
        return ty_new_list(l->items, l->off + (k < n ? k : n), settle);
    }

    /* The elements of the lists a and b, or of b reversed if a is NULL */
    static PyObject *ty_concat(PyObject *a, PyObject *b, int settle) {
        Py_ssize_t na = a ? ty_len(a) : 0, nb = ty_len(b);
        PyObject *t = PyTuple_New(na + nb);
        if (!t) return NULL;
        if (na + nb == 0) return ty_list_of(t, settle);
        if (a) {
            ty_copy(a, &PyTuple_GET_ITEM(t, 0), 1);
            ty_copy(b, &PyTuple_GET_ITEM(t, 0) + na, 1);
        } else {
            ty_copy(b, &PyTuple_GET_ITEM(t, 0) + nb - 1, -1);
        }
        return ty_list_of(t, settle);
    }

    /* The FrozenList of a reversed linked list: None or (element, rest) */
    static PyObject *ty_freeze(PyObject *b, int settle) {
        Py_ssize_t n = 0;
        PyObject *c, *t;
        for (c = b; c != Py_None; c = PyTuple_GET_ITEM(c, 1)) n++;
        t = PyTuple_New(n);
        if (!t) return NULL;
        for (c = b; c != Py_None; c = PyTuple_GET_ITEM(c, 1)) {
            PyObject *x = PyTuple_GET_ITEM(c, 0);
            Py_INCREF(x);
            PyTuple_SET_ITEM(t, --n, x);
        }
        return ty_list_of(t, settle);
    }

    /* Whether two positions are the same. (Tokens from outside may have only lines and columns, or only offsets.) */
    static CYTHON_INLINE int ty_same_pos(ty_pos a, ty_pos b) {
        return a.offset == b.offset && a.line == b.line && a.col == b.col;
    }

    /* Where n > 0 symbols start: the first one that is not empty, or else the end of the last */
    static CYTHON_INLINE ty_pos ty_start_of(const ty_entry *e, int n) {
        int i;
        for (i = 0; i < n; i++)
            if (!ty_same_pos(e[i].start, e[i].end)) return e[i].start;
        return e[n - 1].end;
    }

    /* The location of the reduction */
    static CYTHON_INLINE PyObject *ty_act_loc(ty_act *a) {
        if (!a->loc) a->loc = ty_new_loc(a->start, a->end);
        return a->loc;
    }

    /* The location of its symbol i (borrowed) */
    static CYTHON_INLINE PyObject *ty_sym_loc(ty_act *a, int i) {
        ty_entry *e = &a->rhs[i];
        if (!e->loc) e->loc = ty_new_loc(e->start, e->end);
        return e->loc;
    }

    /* The location of its symbols lo to hi - 1, those of an inlined rule; if there are none, the end of
       the symbol before them (as _range_loc in the module) */
    static PyObject *ty_range_loc(ty_act *a, int lo, int hi) {
        ty_pos p;
        if (lo < hi) return ty_new_loc(ty_start_of(a->rhs + lo, hi - lo), a->rhs[hi - 1].end);
        p = lo > 0 ? a->rhs[lo - 1].end : a->start;
        return ty_new_loc(p, p);
    }

    /* Whether o is a FrozenList: one of a token or an extern may be none (0 and an error then) */
    static CYTHON_INLINE int ty_is_list(PyObject *o) {
        if (PyObject_TypeCheck(o, ty_List)) return 1;
        PyErr_Format(PyExc_TypeError, "expected a FrozenList, got %.100s", Py_TYPE(o)->tp_name);
        return 0;
    }

    /* Run an action that only builds values, given as code for a stack machine: pairs of an operation
       and its argument. Most actions are of this kind, and as data they cost little to compile and run as
       fast as C code would (the time goes to allocating). */
    static PyObject *ty_run(const int *pc, ty_act *a) {
        PyObject *stack[TY_STACK];
        PyObject **sp = stack, *v;
        int n;
        for (;; pc += 2) {
            n = pc[1];
            switch (pc[0]) {
            case TY_SLOT: v = a->rhs[n].value; Py_INCREF(v); break;
            case TY_CONST: v = ty_consts[n]; Py_INCREF(v); break;
            case TY_LOC: v = ty_act_loc(a); Py_XINCREF(v); break;
            case TY_SYM_LOC: v = ty_sym_loc(a, n); Py_XINCREF(v); break;
            /* The location of symbols n to pc[2] - 1 */
            case TY_RANGE: v = ty_range_loc(a, n, pc[2]); pc += 2; break;
            /* A value that is used more than once, and stays on the stack */
            case TY_LOAD: v = stack[n]; Py_INCREF(v); break;
            case TY_NODE: sp -= ty_classes[n].fields; v = ty_node(n, sp, a->settle); break;
            case TY_TUPLE: sp -= n; v = ty_tuple(n, sp, a->settle); break;
            case TY_LIST:
                sp -= n;
                v = ty_new_list(ty_tuple(n, sp, a->settle), 0, a->settle);
                break;
            case TY_PREPEND: /* head, tail */
            case TY_APPEND:
                sp -= 2;
                v = !ty_is_list(sp[1]) || (pc[0] == TY_APPEND && !ty_is_list(sp[0])) ? NULL : pc[0] == TY_PREPEND ? ty_cons(sp[0], sp[1], a->settle) : ty_concat(sp[0], sp[1], a->settle);
                Py_DECREF(sp[0]);
                Py_DECREF(sp[1]);
                break;
            case TY_REVERSE:
                sp--;
                v = ty_is_list(*sp) ? ty_concat(NULL, *sp, a->settle) : NULL;
                Py_DECREF(*sp);
                break;
            default: /* TY_RETURN */
                v = *--sp;
                while (sp > stack) Py_DECREF(*--sp);
                return v;
            }
            if (!v) {
                while (sp > stack) Py_DECREF(*--sp);
                return NULL;
            }
            *sp++ = v;
        }
    }

    /* Run the action of a production whose kind is not UNIT or FUNC */
    static CYTHON_INLINE PyObject *ty_simple(int p, ty_act *a) {
        PyObject *v, *parts[2];
        int x = ty_prod_arg[p];
        switch (ty_prod_kind[p]) {
        case TY_NONE: v = Py_None; Py_INCREF(v); return v;
        case TY_PICK: v = a->rhs[x].value; Py_INCREF(v); return v;
        case TY_EMPTY: return ty_new_list(PyTuple_New(0), 0, a->settle);
        case TY_FREEZE: return ty_freeze(a->rhs[0].value, a->settle);
        case TY_CONS:
            parts[0] = a->rhs[x].value;
            parts[1] = ty_prod_arg2[p] < 0 ? Py_None : a->rhs[ty_prod_arg2[p]].value;
            Py_INCREF(parts[0]);
            Py_INCREF(parts[1]);
            return ty_tuple(2, parts, a->settle);
        default: return ty_run(ty_code + x, a);
        }
    }

    static CYTHON_INLINE void ty_free_entry(ty_entry *e) {
        Py_DECREF(e->value);
        Py_XDECREF(e->loc);
    }

    /* Whether x fits in 64 bits (1), or not (0) */
    static CYTHON_INLINE int ty_fits(PyObject *x) {
        int overflow = 0;
        long long v = PyLong_AsLongLongAndOverflow(x, &overflow);
        if (v == -1 && PyErr_Occurred()) return -1;
        return !overflow;
    }

    /* The kind of a token from outside: -1 if it is too large for any grammar, -2 with an error if it is
       no integer */
    static CYTHON_INLINE int ty_kind(PyObject *x) {
        int overflow = 0;
        long long v = PyLong_AsLongLongAndOverflow(x, &overflow);
        if (v == -1 && !overflow && PyErr_Occurred()) return -2;
        return overflow || v < 0 || v > INT_MAX ? -1 : (int)v;
    }

    /* Name a class of this module as the class it stands for: type.__module__, __name__ and __qualname__
       come from tp_name. The string is never freed, like the class. */
    static int ty_name_type(PyTypeObject *t, const char *name, int sequence) {
        char *s = (char *)PyMem_Malloc(strlen(name) + 1);
        if (!s) {
            PyErr_NoMemory();
            return -1;
        }
        strcpy(s, name);
        t->tp_name = s;
    #ifdef Py_TPFLAGS_SEQUENCE
        /* As collections.abc.Sequence sets it (for match statements) */
        if (sequence) t->tp_flags |= Py_TPFLAGS_SEQUENCE;
    #endif
        PyType_Modified(t);
        return 0;
    }

    static int ty_set_attr(PyTypeObject *t, PyObject *name, PyObject *v) {
        int r = PyDict_SetItem(t->tp_dict, name, v);
        PyType_Modified(t);
        return r;
    }

    /* Read-only attributes for the fields of a class: the same descriptors as those of __slots__, which
       the interpreter reads faster than properties */
    static int ty_add_field(PyTypeObject *t, PyObject *name, int i) {
        PyMemberDef *m = (PyMemberDef *)PyMem_Calloc(1, sizeof(PyMemberDef));
        PyObject *d;
        const char *s = PyUnicode_AsUTF8(name);
        int r;
        if (!m || !s) return -1;
        m->name = s; /* interned with the class's dict: lives as long as the class */
        m->type = T_OBJECT_EX;
        m->offset = sizeof(PyObject) + i * sizeof(PyObject *);
        m->flags = READONLY;
        d = PyDescr_NewMember(t, m);
        if (!d) return -1;
        r = ty_set_attr(t, name, d);
        Py_DECREF(d);
        return r;
    }

    static int ty_layout_ok(PyTypeObject *t, int fields) {
        return t->tp_basicsize == (Py_ssize_t)(sizeof(PyObject) + fields * sizeof(PyObject *)) && t->tp_itemsize == 0;
    }
    /* Cython sets the fields of a new object to None: make head NULL */
    static void ty_no_head(PyObject *o) { Py_CLEAR(((ty_list *)o)->head); }

    static int ty_loc_layout_ok(PyTypeObject *t) { return t->tp_basicsize == sizeof(ty_loc); }

    static int ty_list_layout_ok(PyTypeObject *t) { return t->tp_basicsize == sizeof(ty_list); }

    /* Replace field i of a node */
    static void ty_set_field(PyObject *o, int i, PyObject *v) {
        PyObject *old = TY_FIELDS(o)[i];
        Py_INCREF(v);
        TY_FIELDS(o)[i] = v;
        Py_XDECREF(old);
        /* (A node changed behind its back can be part of a cycle) */
        if (!PyObject_GC_IsTracked(o)) PyObject_GC_Track(o);
    }

    /* The class of ty_classes that t is or extends, or -1 */
    static int ty_class_of(PyTypeObject *t) {
        for (; t; t = t->tp_base) {
            ty_slot *s = ty_find(t);
            if (s->type && s->cls >= 0) return s->cls;
        }
        return -1;
    }

    /* Whether the fields of two nodes are equal, compared as the dataclasses of this Python version do:
       up to 3.12 as tuples (where a value equals itself), since 3.13 with == */
    static int ty_equal(PyObject *a, PyObject *b, int n) {
        int i;
        for (i = 0; i < n; i++) {
            PyObject *x = TY_FIELDS(a)[i], *y = TY_FIELDS(b)[i], *r;
            int t;
    #if PY_VERSION_HEX < 0x030D0000
            if (x == y) continue;
    #endif
            Py_INCREF(x);
            Py_INCREF(y);
            r = PyObject_RichCompare(x, y, Py_EQ);
            Py_DECREF(x);
            Py_DECREF(y);
            if (!r) return -1;
            t = PyObject_IsTrue(r);
            Py_DECREF(r);
            if (t <= 0) return t;
        }
        return 1;
    }
    """
    enum: TY_OWNED, TY_LEAF, TY_UNIT, TY_FUNC, TY_NPRODS, TY_NCLASSES, TY_NTYPES, TY_NCONSTS, TY_MAX_RHS
    ctypedef struct ty_slot:
        PyTypeObject* type
        int kind
        int cls
    ctypedef struct ty_class:
        PyTypeObject* type
        int fields
        int shown
        int closed
    ctypedef struct ty_pos:
        long long offset
        int line
        int col
    ctypedef struct ty_entry:
        PyObject* value
        PyObject* loc
        ty_pos start
        ty_pos end
        int state
        # How deep the value is nested, if that is known to matter
        int nested
    ctypedef struct ty_act:
        ty_entry* rhs
        int n
        int settle
        int depth
        ty_pos start
        ty_pos end
        PyObject* loc
        PyObject* externs
    ty_slot* ty_types
    size_t ty_types_mask
    ty_class ty_classes[]
    PyObject* ty_consts[]
    const int ty_prod_lhs[]
    const int ty_prod_len[]
    int ty_nested(int, ty_entry*)
    const int ty_prod_kind[]
    const int ty_prod_arg[]
    const int ty_prod_settle[]
    PyTypeObject* ty_Loc
    PyTypeObject* ty_List
    PyObject* ty_no_items
    ty_slot* ty_find(PyTypeObject*)
    PyObject* ty_new_loc_ "ty_new_loc"(ty_pos, ty_pos) except NULL
    object ty_new_loc(ty_pos, ty_pos)
    bint ty_same_pos(ty_pos, ty_pos)
    object ty_tuple(int, PyObject**, int)
    object ty_new_list(PyObject*, Py_ssize_t, int)
    object ty_list_of(PyObject*, int)
    object ty_node(int, PyObject**, int)
    Py_ssize_t ty_len(PyObject*)
    object ty_cons(PyObject*, PyObject*, int)
    int ty_flatten(PyObject*) except -1
    object ty_at(PyObject*, Py_ssize_t)
    object ty_rest(PyObject*, Py_ssize_t, int)
    object ty_concat(PyObject*, PyObject*, int)
    void ty_no_head(PyObject*)
    PyObject* ty_act_loc(ty_act*) except NULL
    PyObject* ty_sym_loc(ty_act*, int) except NULL
    object ty_range_loc(ty_act*, int, int)
    ty_pos ty_start_of(ty_entry*, int)
    PyObject* ty_simple(int, ty_act*) except NULL
    void ty_free_entry(ty_entry*)
    int ty_fits(object) except -1
    int ty_kind(object) except? -2
    int ty_name_type(PyTypeObject*, const char*, int) except -1
    int ty_set_attr(PyTypeObject*, object, object) except -1
    int ty_add_field(PyTypeObject*, object, int) except -1
    bint ty_layout_ok(PyTypeObject*, int)
    bint ty_list_layout_ok(PyTypeObject*)
    bint ty_loc_layout_ok(PyTypeObject*)
    PyObject** TY_FIELDS(object)
    void ty_set_field(object, int, object)
    int ty_class_of(PyTypeObject*)
    int ty_equal(object, object, int) except -1

cdef extern from "Python.h":
    void PyObject_GC_UnTrack(void*)
    bint PyObject_IS_GC(PyObject*)
    int Py_EnterRecursiveCall(const char*) except -1
    void Py_LeaveRecursiveCall()
    PyTypeObject* Py_TYPE(object)
    int PyObject_GenericSetAttr(object, object, PyObject*) except -1
    object PyObject_RichCompare(object, object, int)


# The runtime of the module (its globals), and what is used of it here
# False, but not to the compiler
cdef bint NO = False
cdef dict NS = None
cdef object NO_LOC, Pos, FrozenInstanceError, newobj
cdef object host_error, action_error, char_error, quote
cdef object ActionError, ActionError_, Unreachable, Level, Map, SyntaxErrorInfo
cdef object Some, map_some
# (Only in a module whose spec uses them)
cdef object str_contains, str_starts, str_ends, str_slice, str_replace, str_trim, str_trim_start, str_trim_end
cdef object str_lower, str_upper, str_join, str_split, int_of_base, hex_float, unescape
cdef object int_of_string, float_of_string, int_div, int_rem, int_shl, int_shr, char_code, char_of, at, py_deep
cdef object Token, Frame, py_repr, InputNeeded, HandlingError, decide, env_of, nested_too_deep, conv_str, conv_int
# The dataclasses the classes of this module stand for, and the names of their fields
cdef list PURE = [None] * TY_NTYPES
cdef list FIELD_NAMES = [()] * TY_NTYPES


cdef class Node:
    """The base of the AST classes, which behave as the frozen dataclasses of the module (PURE)."""

    def __init__(self, *args, **kwargs):
        cdef int c = ty_class_of(Py_TYPE(self)), i, n = <int>len(args)
        cdef tuple names
        if c < 0:
            if args or kwargs:
                raise TypeError(f"{type(self).__name__}() takes no arguments")
            return
        names = FIELD_NAMES[c]
        loc = NO_LOC
        if n == ty_classes[c].shown and (not kwargs or len(kwargs) == 1 and n < ty_classes[c].fields and names[n] in kwargs):
            for loc in kwargs.values():
                pass
            for i in range(n):
                ty_set_field(self, i, args[i])
            if n < ty_classes[c].fields:
                ty_set_field(self, n, loc)
            return
        # Fields by name, or an error: as the dataclass does it
        o = PURE[c](*args, **kwargs)
        for i in range(ty_classes[c].fields):
            ty_set_field(self, i, getattr(o, names[i]))

    def __repr__(self):
        cdef int c = ty_class_of(Py_TYPE(self)), i
        if c < 0:
            return object.__repr__(self)
        cdef tuple names = FIELD_NAMES[c]
        return type(self).__qualname__ + "(" + ", ".join([f"{names[i]}={<object>TY_FIELDS(self)[i]!r}" for i in range(ty_classes[c].shown)]) + ")"

    def __eq__(self, other):
        cdef int c
        if self is other:
            return True
        if type(self) is not type(other):
            return NotImplemented
        c = ty_class_of(Py_TYPE(self))
        if c < 0:
            return NotImplemented
        return ty_equal(self, other, ty_classes[c].shown) != 0

    def __hash__(self):
        cdef int c = ty_class_of(Py_TYPE(self)), i
        if c < 0:
            return object.__hash__(self)
        Py_EnterRecursiveCall(" while hashing")
        try:
            return hash(tuple([<object>TY_FIELDS(self)[i] for i in range(ty_classes[c].shown)]))
        finally:
            Py_LeaveRecursiveCall()

    def __setattr__(self, name, value):
        cdef int c = ty_class_of(Py_TYPE(self))
        if c >= 0 and (Py_TYPE(self) == ty_classes[c].type or name in FIELD_NAMES[c]):
            raise FrozenInstanceError(f"cannot assign to field {name!r}")
        PyObject_GenericSetAttr(self, name, <PyObject*>value)

    def __delattr__(self, name):
        cdef int c = ty_class_of(Py_TYPE(self))
        if c >= 0 and (Py_TYPE(self) == ty_classes[c].type or name in FIELD_NAMES[c]):
            raise FrozenInstanceError(f"cannot delete field {name!r}")
        PyObject_GenericSetAttr(self, name, NULL)

    # Copies and pickles as the dataclasses do, so that either kind can load what the other wrote
    def __getstate__(self):
        cdef int c = ty_class_of(Py_TYPE(self)), i
        if c < 0:
            return getattr(self, "__dict__", None)
        return [<object>TY_FIELDS(self)[i] for i in range(ty_classes[c].fields)]

    def __setstate__(self, state):
        cdef int c = ty_class_of(Py_TYPE(self)), i = 0
        if c < 0:
            self.__dict__.update(state)
            return
        for v in state:
            if i < ty_classes[c].fields:
                ty_set_field(self, i, v)
            i += 1

    def __reduce_ex__(self, protocol):
        return newobj, (type(self),), self.__getstate__(), None, None


cdef ty_pos pos_of(object p) except *:
    """A Pos (or a tuple of its fields)."""
    cdef ty_pos r
    r.offset, r.line, r.col = p
    return r


cdef inline object pos_obj(ty_pos p):
    return Pos(p.offset, p.line, p.col)


# A quarter of the size of a tuple with two of three integers. It is made for most nodes of an AST
cdef class Loc:
    # The struct ty_loc
    cdef ty_pos a, b

    # (Not __init__: a pickle of the module's named tuple only calls __new__)
    def __cinit__(self, start, end):
        self.a = pos_of(start)
        self.b = pos_of(end)

    @property
    def start(self):
        return pos_obj(self.a)

    @property
    def end(self):
        return pos_obj(self.b)

    def __str__(self):
        return f"{self.a.line}:{self.a.col}-{self.b.line}:{self.b.col}"

    # The rest is as for the named tuple that this class stands for
    _fields = ("start", "end")
    __match_args__ = _fields

    @classmethod
    def _make(cls, iterable):
        return cls(*iterable)

    def _asdict(self):
        return {"start": self.start, "end": self.end}

    def _replace(self, **kwargs):
        start, end = kwargs.pop("start", self.start), kwargs.pop("end", self.end)
        if kwargs:
            raise TypeError(f"Got unexpected field names: {list(kwargs)!r}")
        return type(self)(start, end)

    def __repr__(self):
        return f"{type(self).__name__}(start={self.start!r}, end={self.end!r})"

    def __len__(self):
        return 2

    def __iter__(self):
        return iter((self.start, self.end))

    def __getitem__(self, i):
        return (self.start, self.end)[i]

    def __hash__(self):
        return hash((self.start, self.end))

    def __richcmp__(self, other, int op):
        if isinstance(other, Loc):
            if op == 2 or op == 3:
                same = ty_same_pos(self.a, (<Loc>other).a) and ty_same_pos(self.b, (<Loc>other).b)
                return same if op == 2 else not same
            other = ((<Loc>other).start, (<Loc>other).end)
        elif not isinstance(other, tuple):
            return NotImplemented
        return PyObject_RichCompare((self.start, self.end), other, op)

    def __copy__(self):
        return self

    def __deepcopy__(self, memo):
        return self

    def __reduce__(self):
        return type(self), (self.start, self.end)


def covered(list locs not None):
    """The module's _covered."""
    cdef Loc l, last = locs[len(locs) - 1]
    for l in locs:
        if not ty_same_pos(l.a, l.b):
            return ty_new_loc(l.a, last.b)
    return ty_new_loc(last.b, last.b)


cdef inline tuple elems(FrozenList l):
    ty_flatten(<PyObject*>l)
    return (<tuple>l.items)[l.off :] if l.off else <tuple>l.items


# (No tp_clear, as for tuples: a cycle through an immutable list passes through a mutable object, which has one)
@cython.no_gc_clear
@cython.trashcan(True)
cdef class FrozenList:
    # The struct ty_list. Cython code must not read head, which can be NULL, nor use items before ty_flatten
    cdef object items
    cdef Py_ssize_t off
    cdef Py_hash_t h
    cdef object head

    def __cinit__(self):
        ty_no_head(<PyObject*>self)
        self.items = ()
        self.h = -1

    def __init__(self, items=()):
        t = tuple(items)
        ty_flatten(<PyObject*>self)
        self.items = t
        self.off = 0
        self.h = -1

    @staticmethod
    def _wrap(tuple items not None, Py_ssize_t off=0):
        Py_INCREF(items)
        return ty_new_list(<PyObject*>items, off, 0)

    @property
    def _items(self):
        ty_flatten(<PyObject*>self)
        return self.items

    @property
    def _off(self):
        ty_flatten(<PyObject*>self)
        return self.off

    def _tuple(self):
        """The elements as a tuple."""
        return elems(self)

    def __setattr__(self, name, value):
        raise AttributeError("FrozenList is immutable")

    def __delattr__(self, name):
        raise AttributeError("FrozenList is immutable")

    def __getitem__(self, i):
        cdef Py_ssize_t k, n = ty_len(<PyObject*>self)
        if isinstance(i, slice):
            if i.stop is None and i.step is None and type(i.start) is int and i.start >= 0:
                # A tail: shared
                return ty_rest(<PyObject*>self, min(i.start, n), 0)
            t = elems(self)[i]
            Py_INCREF(t)
            return ty_new_list(<PyObject*>t, 0, 0)
        if type(i) is int and 0 <= i < n:
            k = i
            return ty_at(<PyObject*>self, k)
        return (<object>elems(self))[i]

    def __len__(self):
        return ty_len(<PyObject*>self)

    def __iter__(self):
        return iter(elems(self))

    def __reversed__(self):
        return reversed(elems(self))

    def __contains__(self, x):
        return x in elems(self)

    def __eq__(self, other):
        if isinstance(other, FrozenList):
            return elems(<FrozenList>self) == elems(<FrozenList>other)
        return NotImplemented

    def __hash__(self):
        ty_flatten(<PyObject*>self)
        if self.h == -1:
            Py_EnterRecursiveCall(" while hashing")
            try:
                self.h = hash((FrozenList, elems(self)))
            finally:
                Py_LeaveRecursiveCall()
        return self.h

    def __repr__(self):
        return f"FrozenList({list(elems(self))!r})"

    def __add__(self, other):
        if not isinstance(self, FrozenList) or not isinstance(other, FrozenList):
            return NotImplemented
        return ty_concat(<PyObject*>self, <PyObject*>other, 0)

    def prepend(self, head):
        """New list with an element prepended (``[head, ..self]`` in the spec), in constant time: it shares self."""
        return ty_cons(<PyObject*>head, <PyObject*>self, 1)

    def __copy__(self):
        return self

    def __deepcopy__(self, memo):
        return self

    def __reduce__(self):
        return FrozenList, (elems(self),)


def rest_of(xs):
    """The module's _rest."""
    return ty_rest(lst(xs), min(1, ty_len(lst(xs))), 0)


# ---------------- The grammar's types ----------------

@CLASSES@

cdef tuple constants(dict ns):
    return (@CONSTS@)


# ---------------- Actions and functions ----------------
#
# What generated code uses: the value and location of symbol i, the location of the reduction, and
# operations on lists. a: the reduction the code runs for.

cdef inline object V(ty_act* a, int i):
    return <object>a.rhs[i].value


cdef inline object LOC(ty_act* a):
    return <object>ty_act_loc(a)


cdef inline object SYM_LOC(ty_act* a, int i):
    return <object>ty_sym_loc(a, i)


cdef inline object range_loc(ty_act* a, int lo, int hi):
    return ty_range_loc(a, lo, hi)


#@fx
cdef inline object externs(ty_act* a):
    """What actions get (a.externs) is a list: the externs, then the state of each handler."""
    return (<list>a.externs)[0]


cdef inline object state(ty_act* a, int i):
    return (<list>a.externs)[i + 1]


cdef inline int set_state(ty_act* a, int i, object v) except -1:
    (<list>a.externs)[i + 1] = v
    return 0


#@plain
#- cdef inline object externs(ty_act* a):
#-     return <object>a.externs
#-
#-
#@end
cdef inline object K(int i):
    return <object>ty_consts[i]


cdef int not_list(object x) except -1:
    raise TypeError(f"expected a FrozenList, got {type(x).__name__}")


cdef inline PyObject* lst(object x) except NULL:
    """x, which must be a FrozenList (it can come from an extern)."""
    if not isinstance(x, FrozenList):
        not_list(x)
    return <PyObject*>x


cdef inline Py_ssize_t fl_len(object x) except -1:
    return ty_len(lst(x))


cdef int too_short() except -1:
    raise TypeError("a list from outside the parser is too short")


cdef inline object fl_at(object x, Py_ssize_t i):
    """Element i of a list."""
    if fl_len(x) <= i:
        too_short()
    return ty_at(<PyObject*>x, i)


cdef inline object fl_rest(ty_act* a, object x, Py_ssize_t k):
    """The list x without its first k elements."""
    if fl_len(x) < k:
        too_short()
    return ty_rest(<PyObject*>x, k, a.settle)


cdef inline object item(object x, Py_ssize_t i):
    """Element i of a tuple (which can come from an extern)."""
    if not isinstance(x, tuple) or i >= len(<tuple>x):
        raise TypeError(f"expected a tuple of at least {i + 1} elements, got {type(x).__name__}")
    return (<tuple>x)[i]


cdef inline object fl_new(ty_act* a, object items):
    """The list of the elements of a tuple made for it, or of another iterable."""
    cdef tuple t = tuple(items)
    Py_INCREF(t)
    return ty_list_of(<PyObject*>t, a.settle)


cdef inline object fl_prepend(ty_act* a, object x, object xs):
    return ty_cons(<PyObject*>x, lst(xs), a.settle)


cdef inline object fl_append(ty_act* a, object xs, object ys):
    return ty_concat(lst(xs), lst(ys), a.settle)


cdef inline object fl_reverse(ty_act* a, object xs):
    return ty_concat(NULL, lst(xs), a.settle)


cdef inline object i64(object x):
    """x as a 64-bit two's complement integer (the integer built-ins wrap around)."""
    if ty_fits(x):
        return x
    return ((x + 0x8000000000000000) & 0xFFFFFFFFFFFFFFFF) - 0x8000000000000000


# How deep compiled functions recurse before the rest is left to their Python versions, whose recursion
# does not use the C stack (Pact functions recurse as deep as the values they walk)
cdef enum:
    FN_DEPTH = 400


cdef inline object deep(str name, tuple args):
    """Call the Python version of a function."""
    return py_deep(NS[name], *args)


cdef object located(object loc, object f, tuple args):
    """Call an extern in the action of an inlined rule: its errors are at loc."""
    try:
        return f(*args)
    except ActionError as e:
        raise host_error(e, loc) from None

@FUNCS@

# ---------------- Tables ----------------

cdef enum:
    # No action in the dense action table
    NO_ACTION = -2147483647 - 1


cdef int* ints(Py_ssize_t n, int x) except NULL:
    cdef int* p = <int*>PyMem_Malloc((n + 1) * sizeof(int))
    cdef Py_ssize_t i
    if p == NULL:
        raise MemoryError()
    for i in range(n):
        p[i] = x
    return p


cdef int* numbers(object a) except NULL:
    """The numbers of a table of the module (an array of 8, 16 or 32 bits, signed or not)."""
    cdef Py_ssize_t i, n = len(a)
    cdef int* p = ints(n, 0)
    cdef bytes raw = a.tobytes()
    cdef const char* b = raw
    cdef str kind = a.typecode
    if kind == "B":
        for i in range(n):
            p[i] = (<const unsigned char*>b)[i]
    elif kind == "H":
        for i in range(n):
            p[i] = (<const unsigned short*>b)[i]
    elif kind == "b":
        for i in range(n):
            p[i] = (<const signed char*>b)[i]
    elif kind == "h":
        for i in range(n):
            p[i] = (<const short*>b)[i]
    else:
        for i in range(n):
            p[i] = (<const int*>b)[i]
    return p


cdef class LexData:
    """A lexer table as compiled code reads it: transitions by (state << 8) | byte, with the byte
    classes folded in (-1: none); the accept code of each state (0: none, 1: skip); the start state; the
    converter of each terminal (or None)."""

    cdef int* trans
    cdef int* accept
    cdef tuple convs
    cdef int start
    cdef Py_ssize_t states
    #@if modes
    # The module's tables, which have those of the lexical contexts
    cdef object t
    # The first special code of accept, and the first kind of a kept skip
    cdef int special_from, kinds
    #@end

    def __init__(self, t):
        cdef Py_ssize_t states = len(t.accept), nc = len(t.trans) // states, s, b
        cdef const unsigned char* bc = t.byte_class
        cdef int* src = numbers(t.trans)
        cdef int to
        self.states = states
        try:
            self.trans = ints(states * 256, -1)
            for s in range(states):
                for b in range(256):
                    to = src[s * nc + bc[b]]
                    if to:
                        self.trans[(s << 8) | b] = to
        finally:
            PyMem_Free(src)
        self.accept = ints(states, 0)
        for s in range(states):
            self.accept[s] = t.accept[s]
        self.start = t.start
        #@if modes
        self.t = t
        #@end
        #@if contexts
        self.special_from = t.special_from
        #@end
        #@if kept
        self.kinds = t.kinds
        #@end
        self.convs = tuple([t.convert.get(k) for k in range(max(max(t.accept), max(t.convert, default=0), 0) + 1)])

    def __dealloc__(self):
        PyMem_Free(self.trans)
        PyMem_Free(self.accept)


cdef int expand(int* out, Py_ssize_t width, row, ptr, cols, codes, default) except -1:
    """Write the entries of row number row[s] into row s of the dense table out: the codes, or without
    them the reduction default[s]."""
    cdef int* r = NULL
    cdef int* p = NULL
    cdef int* c = NULL
    cdef int* x = NULL
    cdef Py_ssize_t s, i
    try:
        r = numbers(row)
        p = numbers(ptr)
        c = numbers(cols)
        x = numbers(codes if default is None else default)
        for s in range(len(row)):
            for i in range(p[r[s]], p[r[s] + 1]):
                out[s * width + c[i]] = x[i] if default is None else -x[s] - 2
    finally:
        PyMem_Free(r)
        PyMem_Free(p)
        PyMem_Free(c)
        PyMem_Free(x)
    return 0


cdef class ParseData:
    """The action and goto tables of a configuration as dense tables."""

    cdef int* action
    cdef int* goto
    # The production by which the states from `reducing` on reduce before the next token is read
    cdef int* default
    cdef int reducing
    cdef Py_ssize_t nterms, nnts
    #@fx
    # How a token is read (see _read_step in the module). bases: by terminal, its column plus 1, or 0
    cdef int* bases
    cdef int* reads
    cdef int* steps
    cdef Py_ssize_t width
    #@end

    def __init__(self, tables):
        cdef Py_ssize_t n = len(tables.act_row)
        sh = tables.shared
        self.nterms = len(tables.term_names)
        self.nnts = len(tables.nt_names)
        self.default = numbers(tables.act_default)
        self.reducing = tables.reducing
        self.action = ints(n * self.nterms, NO_ACTION)
        self.goto = ints(n * self.nnts, -1)
        expand(self.action, self.nterms, tables.act_row, sh.act_ptr, sh.act_cols, sh.act_codes, None)
        expand(self.action, self.nterms, tables.act_row, sh.act_default_ptr, sh.act_defaults, None, tables.act_default)
        expand(self.goto, self.nnts, tables.goto_row, sh.goto_ptr, sh.goto_cols, sh.goto_codes, None)
        #@fx
        self.bases = ints(self.nterms, 0)
        for k, col in tables.bases.items():
            self.bases[k] = col + 1
        self.width = len(tables.bases)
        self.reads = numbers(tables.reads)
        self.steps = numbers(tables.steps)
        #@end

    def __dealloc__(self):
        #@fx
        PyMem_Free(self.bases)
        PyMem_Free(self.reads)
        PyMem_Free(self.steps)
        #@end
        PyMem_Free(self.default)
        PyMem_Free(self.action)
        PyMem_Free(self.goto)


# ---------------- Module side ----------------


cdef int add_type(object t, int kind, int cls) except -1:
    cdef ty_slot* s = ty_find(<PyTypeObject*>t)
    s.type = <PyTypeObject*>t
    s.kind = kind
    s.cls = cls
    return 0


cdef class Signature:
    """The __signature__ of a class (for inspect), made when asked for."""

    cdef object pure

    def __init__(self, pure):
        self.pure = pure

    def __get__(self, obj, cls):
        import inspect
        return inspect.signature(self.pure)


cdef int borrow(type t, object pure, names) except -1:
    """Give t the attributes of the class it stands for."""
    ty_name_type(<PyTypeObject*>t, f"{pure.__module__}.{pure.__qualname__}".encode(), 0)
    for name in names:
        v = getattr(pure, name, None)
        if v is not None:
            ty_set_attr(<PyTypeObject*>t, name, v)
    return 0


cdef class Runtime:
    """The compiled side of the module, which calls the methods below while it is loaded and later."""

    # Tables as compiled code reads them, by id() of the module's tables: (tables, data)
    cdef dict lex_data, parse_data
    # Keeps the types in ty_types alive
    cdef object types

    def __init__(self):
        global ty_types_mask, ty_types, ty_Loc, ty_List, ty_no_items, NO_LOC, Pos, FrozenInstanceError, newobj, Map
        import collections.abc
        import copyreg
        import dataclasses
        cdef size_t size = 16, n = TY_NTYPES + <int>len(LEAVES) + 8

        ns = NS
        self.lex_data = {}
        self.parse_data = {}
        while size < 2 * n:
            size *= 2
        ty_types = <ty_slot*>PyMem_Calloc(size, sizeof(ty_slot))
        if ty_types == NULL:
            raise MemoryError()
        ty_types_mask = size - 1
        FrozenInstanceError = dataclasses.FrozenInstanceError
        newobj = copyreg.__newobj__
        Map = ns["Map"]
        Pos = ns["Pos"]
        self.types = (Pos, FrozenList)
        # The module's Loc from here on
        ty_Loc = <PyTypeObject*>Loc
        if not ty_loc_layout_ok(ty_Loc):
            raise ImportError("unexpected layout of Loc")
        ty_name_type(ty_Loc, f"{ns['__name__']}.Loc".encode(), 0)
        ty_set_attr(ty_Loc, "__doc__", ns["Loc"].__doc__)
        ns["Loc"] = Loc
        NO_LOC = ns["NO_LOC"] = Loc(ns["START_POS"], ns["START_POS"])
        ty_List = <PyTypeObject*>FrozenList
        if not ty_list_layout_ok(ty_List):
            raise ImportError("unexpected layout of FrozenList")
        empty = ()
        Py_INCREF(empty)
        ty_no_items = NULL
        empty = ty_new_list(<PyObject*>empty, 0, 1)
        Py_INCREF(empty)
        ty_no_items = <PyObject*>empty
        for t in self.types:
            add_type(t, TY_OWNED, -1)
        # The module's FrozenList from here on
        seq = collections.abc.Sequence
        ty_name_type(ty_List, f"{ns['__name__']}.FrozenList".encode(), 1)
        ty_set_attr(ty_List, "index", seq.index)
        ty_set_attr(ty_List, "count", seq.count)
        ty_set_attr(ty_List, "__class_getitem__", classmethod(type(list[int])))
        ty_set_attr(ty_List, "__doc__", ns["FrozenList"].__doc__)
        seq.register(FrozenList)
        ns["FrozenList"] = FrozenList
        ns["_rest"] = rest_of
        ns["_onew"] = new

    def classes(self):
        """Put the AST classes in the place of the module's dataclasses."""
        cdef int c
        cdef type t
        ns = NS
        types = [ns["SyntaxErrorInfo"]]
        add_type(types[0], TY_OWNED, -1)
        for c, (name, t) in enumerate(CLASSES):
            pure = ns[name]
            types.append(pure)
            PURE[c] = pure
            FIELD_NAMES[c] = ()
            if c < TY_NCLASSES:
                FIELD_NAMES[c] = tuple(pure.__dataclass_fields__)
                if not ty_layout_ok(<PyTypeObject*>t, ty_classes[c].fields) or len(FIELD_NAMES[c]) != ty_classes[c].fields:
                    raise ImportError(f"unexpected layout of {name}")
                ty_classes[c].type = <PyTypeObject*>t
                add_type(t, TY_OWNED if ty_classes[c].closed else 0, c)
                borrow(t, pure, ("__doc__", "__annotations__", "__match_args__", "__dataclass_fields__", "__dataclass_params__", "__slots__", "__replace__"))
                ty_set_attr(<PyTypeObject*>t, "__signature__", Signature(pure))
                if hasattr(pure, "_ctor_"):
                    ty_set_attr(<PyTypeObject*>t, "_ctor_", t)
                for i, f in enumerate(FIELD_NAMES[c]):
                    ty_add_field(<PyTypeObject*>t, f, i)
            else:
                borrow(t, pure, ("__doc__", "__annotations__", "__slots__"))
            ns[name] = t
        self.types += tuple(types)

    def functions(self, prods):
        """Called when the module's runtime, types and functions are complete: _PRODS with compiled actions."""
        global Some, map_some
        global host_error, action_error, char_error, quote
        global ActionError, ActionError_, Unreachable, Level, SyntaxErrorInfo, int_of_string, float_of_string, int_div, int_rem
        global int_shl, int_shr, char_code, char_of, at, py_deep, Token, Frame, py_repr, InputNeeded, HandlingError, decide, env_of, nested_too_deep
        global conv_str, conv_int
        global str_contains, str_starts, str_ends, str_slice, str_replace, str_trim, str_trim_start, str_trim_end
        global str_lower, str_upper, str_join, str_split, int_of_base, hex_float, unescape
        cdef int i
        ns = NS
        ns["_covered"] = covered
        host_error = ns["_host_error"]
        action_error = ns["_action_error"]
        char_error = ns["_char_error"]
        quote = ns["_quote"]
        ActionError = ns["ActionError"]
        ActionError_ = ns["_ActionError"]
        Unreachable = ns["_Unreachable"]
        Level = ns["Level"]
        SyntaxErrorInfo = ns["SyntaxErrorInfo"]
        int_of_string = ns["_int_of_string"]
        # (Only in a module with options in options)
        Some = ns.get("Some")
        map_some = ns.get("_map_some")
        float_of_string = ns["_float_of_string"]
        str_contains = ns.get("_str_contains")
        str_starts = ns.get("_str_starts")
        str_ends = ns.get("_str_ends")
        str_slice = ns.get("_str_slice")
        str_replace = ns.get("_str_replace")
        str_trim = ns.get("_str_trim")
        str_trim_start = ns.get("_str_trim_start")
        str_trim_end = ns.get("_str_trim_end")
        str_lower = ns.get("_str_lower")
        str_upper = ns.get("_str_upper")
        str_join = ns.get("_str_join")
        str_split = ns.get("_str_split")
        int_of_base = ns.get("_int_of_base")
        hex_float = ns.get("_hex_float")
        unescape = ns.get("_unescape")
        int_div = ns["_int_div"]
        int_rem = ns["_int_rem"]
        int_shl = ns["_int_shl"]
        int_shr = ns["_int_shr"]
        char_code = ns["_char_code"]
        char_of = ns["_char_of"]
        at = ns["_at"]
        py_deep = ns["_deep"]
        Token = ns["Token"]
        Frame = ns["_Frame"]
        py_repr = ns["_py_repr"]
        InputNeeded = ns["InputNeeded"]
        HandlingError = ns["HandlingError"]
        decide = ns["_decide"]
        #@plain
        #- env_of = ns["_env_of"]
        #@end
        nested_too_deep = ns["_nested_too_deep"]
        conv_str = ns["_conv_str"]
        conv_int = ns["_conv_int"]
        cs = constants(ns)
        for i in range(len(cs)):
            c = cs[i]
            Py_INCREF(c)
            Py_XDECREF(ty_consts[i])
            ty_consts[i] = <PyObject*>c
        for name in LEAVES:
            add_type(ns[name], TY_LEAF, -1)
        if len(prods) != TY_NPRODS:
            raise ImportError("this extension is not for this parser")
        out = []
        for i in range(len(prods)):
            lhs, n, fn, nesting = prods[i]
            if fn is not ns["_m_first"] and fn is not ns["_m_none"]:
                fn = Action(i)
            out.append((lhs, n, fn, nesting))
        return tuple(out)

    def check(self, f):
        """The compiled version of a function `#[check]` calls."""
        return Check(CHECKS[f.__name__])

    def setter(self, cls, str field):
        """A function that sets a field of a new object, for the module's own (Python) functions."""
        if isinstance(cls, type) and issubclass(cls, Node):
            return Setter(FIELD_NAMES[ty_class_of(<PyTypeObject*>cls)].index(field))
        return getattr(cls, field).__set__

    cdef LexData lexer_data(self, t):
        hit = self.lex_data.get(id(t))
        if hit is not None and hit[0] is t:
            return hit[1]
        d = LexData(t)
        self.lex_data[id(t)] = (t, d)
        return d

    cdef ParseData tables_data(self, tables):
        hit = self.parse_data.get(id(tables))
        if hit is not None and hit[0] is tables:
            return hit[1]
        d = ParseData(tables)
        self.parse_data[id(tables)] = (tables, d)
        return d

    #@if kept
    def lexer(self, t, str text, externs, skipped):
        """The tokens of text, like the module's _lex_py."""
        return Lexer(self.lexer_data(t), text, externs, skipped)
        #@else
    #@- def lexer(self, t, str text, externs):
        #@- """The tokens of text, like the module's _lex_py."""
        #@- return Lexer(self.lexer_data(t), text, externs)
        #@end

    def parse(self, tables, int state, it, externs, max_depth):
        """The module's _fast."""
        return parse(tables, self.tables_data(tables), state, it, externs, max_depth)


cdef object RUNTIME = None


def attach(dict ns):
    """The Runtime for the module with these globals. The classes and constants here belong to one
    module, so a second copy of it (the same file loaded under another name) gets None."""
    global NS, RUNTIME
    if NS is None:
        NS = ns
        RUNTIME = Runtime()
    elif NS is not ns:
        return None
    else:
        # The module is being reloaded
        RUNTIME = Runtime()
    return RUNTIME


def new(cls):
    """cls.__new__(cls), for the module's own functions (object.__new__ refuses the classes here)."""
    return cls.__new__(cls)


cdef class Setter:
    cdef int i

    def __init__(self, int i):
        self.i = i

    def __call__(self, Node o not None, v):
        ty_set_field(o, self.i, v)


cdef inline PyObject* run_action(int p, ty_act* a) except NULL:
    """Run the action of production p; a new reference to its value."""
    cdef object r
    if ty_prod_kind[p] == TY_FUNC:
        r = FUNCS[ty_prod_arg[p]](a)
        Py_INCREF(r)
        return <PyObject*>r
    return ty_simple(p, a)


cdef int fill(ty_entry* e, object value, object loc) except -1:
    """Set an entry that borrows its references from a value and a Loc."""
    if not isinstance(loc, Loc):
        raise TypeError(f"expected a Loc, got {type(loc).__name__}")
    e.value = <PyObject*>value
    e.loc = <PyObject*>loc
    e.start = (<Loc>loc).a
    e.end = (<Loc>loc).b
    return 0


cdef class Action:
    """The action of a production, for the loops written in Python (checkpoints, recovery, GLR)."""

    cdef int p

    def __init__(self, int p):
        self.p = p

    def __call__(self, list v not None, list l not None, loc, externs):
        # The lists hold the references while the action runs
        cdef ty_entry rhs[TY_MAX_RHS + 1]
        cdef ty_entry at_
        cdef ty_act a
        cdef int i
        cdef PyObject* r
        if len(v) != ty_prod_len[self.p] or len(l) != len(v):
            raise ValueError("wrong number of values")
        for i in range(<int>len(v)):
            fill(&rhs[i], v[i], l[i])
        fill(&at_, None, loc)
        a.rhs = rhs
        a.n = <int>len(v)
        a.settle = ty_prod_settle[self.p]
        a.depth = 0
        a.loc = <PyObject*>loc
        a.start = at_.start
        a.end = at_.end
        a.externs = <PyObject*>externs
        r = run_action(self.p, &a)
        o = <object>r
        Py_XDECREF(r)
        return o


cdef class Check:
    """A function that `#[check]` calls (the module's _run_check)."""

    cdef int i

    def __init__(self, int i):
        self.i = i

    def __call__(self, externs, loc, reporter, value):
        cdef ty_act a
        a.rhs = NULL
        a.n = 0
        a.settle = 0
        a.depth = 0
        a.loc = NULL
        #@fx
        host = [externs]
        a.externs = <PyObject*>host
        #@plain
        #- a.externs = <PyObject*>externs
        #@end
        return run_check(self.i, &a, loc, reporter, value)


# ---------------- Lexing ----------------


cdef class Lexer:
    """An iterator over the tokens of a text. The parsing loop reads the kind, value and location of
    each token from the lexer (advance) without building a Token."""

    cdef bytes data, raw
    cdef const unsigned char* p
    cdef const unsigned char* r
    cdef Py_ssize_t n
    cdef LexData d
    cdef object externs
    # Where reading continues (off counts bytes, chars characters)
    cdef Py_ssize_t off, chars, line, col
    # The token read last: kind, value, its start and end, and the byte range of its text
    cdef int kind
    cdef object value
    cdef ty_pos first, last
    cdef Py_ssize_t start, end
    cdef bint done
    # What lexing remembers (see _Far in the module), and up to where
    cdef set seen
    cdef Py_ssize_t far_end
    #@if contexts
    # The contexts that were entered, and where; the start state of the innermost
    cdef list stack
    cdef int first_state
    #@end
    #@if kept
    cdef object skipped
    #@end
    #@if pieces
    # Of the kept skip that is being read: its kind (0: none), how many contexts are around it, and where it
    # starts, as a byte and a position
    cdef int piece
    cdef Py_ssize_t piece_depth, piece_from
    cdef ty_pos piece_start
    #@end

    #@if kept
    def __init__(self, LexData d not None, str text not None, externs, skipped):
        self.skipped = skipped
        if skipped is not None:
            skipped._clear()
        #@else
    #@- def __init__(self, LexData d not None, str text not None, externs):
        #@end
        #@if contexts
        self.stack = []
        self.first_state = d.start
        #@end
        #@if pieces
        self.piece = 0
        self.piece_depth = self.piece_from = 0
        #@end
        # (raw differs from data only where text has surrogates: see _encode in the module)
        self.data, self.raw = NS["_encode"](text)
        self.p = self.data
        self.r = self.raw
        self.n = len(self.data)
        if self.n >= 2**31 - 1:
            raise OverflowError("the text is too long")
        self.d = d
        self.externs = externs
        self.off = 0
        self.chars = 0
        self.line = 1
        self.col = 1
        self.kind = 0
        self.value = None
        self.first = self.last = self.here()
        self.start = 0
        self.end = 0
        self.done = False
        self.seen = None
        self.far_end = 0

    def __iter__(self):
        return self

    def __next__(self):
        if self.done:
            raise StopIteration
        self.advance()
        return self.token()

    cdef object loc(self):
        return ty_new_loc(self.first, self.last)

    cdef object text(self):
        """The text of the token read last."""
        # (A byte inside a character, see _bad_char)
        if self.kind == 1 and self.end == self.start + 1 and self.p[self.start] >= 0x80:
            return "\ufffd"
        return (<const char*>self.r)[self.start : self.end].decode("utf-8", "surrogatepass")

    cdef object token(self):
        """The token read last."""
        tok = tuple.__new__(Token, (self.kind, self.value, self.loc(), self.text()))
        # As for the values of actions: its Loc is not tracked
        if not PyObject_IS_GC(<PyObject*>self.value):
            PyObject_GC_UnTrack(<void*>tok)
        return tok

    cdef inline ty_pos here(self) noexcept:
        """The position of self.off."""
        cdef ty_pos p
        p.offset = self.chars
        p.line = <int>self.line
        p.col = <int>self.col
        return p

    cdef inline void move(self, Py_ssize_t end) noexcept:
        """Move self.off to end, counting lines and characters (bytes that do not continue a UTF-8 sequence)."""
        cdef const unsigned char* p = self.p
        cdef Py_ssize_t i, line = self.line, col = self.col, inner = 0
        cdef unsigned char b
        for i in range(self.off, end):
            b = p[i]
            if b == 10:
                line += 1
                col = 1
            elif b & 0xC0 != 0x80:
                col += 1
            else:
                inner += 1
        self.chars += end - self.off - inner
        self.off = end
        self.line = line
        self.col = col

    cdef Py_ssize_t match_far(self, Py_ssize_t start, int* acc) except -2:
        """_Far.match of the module."""
        cdef const unsigned char* p = self.p
        cdef const int* trans = self.d.trans
        cdef Py_ssize_t i = start, last = start, j
        cdef long long states = self.d.states
        #@if contexts
        cdef int state = self.first_state, last_state = state
        #@else
        #@- cdef int state = self.d.start, last_state = state
        #@end
        acc[0] = 0
        while i < self.n:
            state = trans[(state << 8) | p[i]]
            if state < 0:
                break
            i += 1
            if self.d.accept[state]:
                last = i
                last_state = state
                acc[0] = self.d.accept[state]
            elif i & 31 == 0 and i < self.far_end and i * states + state in self.seen:
                break
        if i - last > 64:
            if self.seen is None:
                self.seen = set()
            state = last_state
            for j in range(last + 1, i):
                state = trans[(state << 8) | p[j - 1]]
                if j & 31 == 0:
                    self.seen.add(j * states + state)
            self.far_end = max(self.far_end, i)
        return last - start if last > start else -1

    #@if kept
    cdef str between(self, Py_ssize_t start, Py_ssize_t end):
        return (<const char*>self.r)[start : end].decode("utf-8", "surrogatepass")

    #@end
    #@if contexts
    cdef int special(self, int code, Py_ssize_t start, int* kind, int* conv) except -1:
        """A text from start (self.first) to self.off with a special code: its kind and the code of its
        conversion. Returns 1 if it is done with, and 2 if self has the error of too many contexts."""
        cdef int step
        kind[0], conv[0], step = self.d.t.special[code - self.d.special_from]
        #@if pieces
        if kind[0] >= self.d.kinds and step > 1:
            self.piece = kind[0]
            self.piece_start = self.first
            self.piece_from = start
            self.piece_depth = len(self.stack)
        #@end
        if step > 1:
            if len(self.stack) == NS["_MAX_CONTEXTS"]:
                # The rest of the input is not read
                self.last = self.here()
                self.kind = 1
                self.end = self.off
                loc = self.loc()
                self.value = NS["_too_deep"](loc, self.text())
                #@if kept
                if self.skipped is not None:
                    self.skipped._token(loc)
                #@end
                self.stack.clear()
                self.move(self.n)
                return 2
            self.stack.append((step - 2, pos_obj(self.first)))
        elif step and self.stack:
            self.stack.pop()
        self.first_state = self.d.t.starts[self.stack[len(self.stack) - 1][0]] if self.stack else self.d.start
        #@if pieces
        if self.piece:
            if len(self.stack) == self.piece_depth:
                if self.skipped is not None:
                    self.first = self.piece_start
                    self.last = self.here()
                    self.skipped._add(self.piece, self.between(self.piece_from, self.off), self.loc())
                self.piece = 0
            return 1
        #@end
        return 0

    #@end
    cdef int advance(self) except -1:
        """Read the next token and return its kind."""
        cdef const unsigned char* p = self.p
        cdef Py_ssize_t n = self.n, start, i, last_len, w
        cdef int state, last_acc, a
        cdef const int* trans = self.d.trans
        cdef const int* accept = self.d.accept
        cdef long long num
        #@if contexts
        cdef int special_from = self.d.special_from, kind, done
        #@end
        while True:
            start = self.off
            self.start = start
            if start >= n:
                #@if contexts
                if self.stack:
                    unclosed = NS["_unclosed"](self.d.t, self.stack, pos_obj(self.here()))
                    self.stack.clear()
                    if unclosed is not None:
                        self.kind = 1
                        self.value = unclosed
                        self.first = self.last = self.here()
                        self.end = start
                        return 1
                #@end
                self.kind = 0
                self.value = None
                self.first = self.last = self.here()
                self.end = start
                #@if kept
                if self.skipped is not None:
                    self.skipped._token(self.loc())
                #@end
                self.done = True
                return 0
            #@if contexts
            state = self.first_state
            #@else
            #@- state = self.d.start
            #@end
            i = start
            last_len = -1
            last_acc = 0
            if start < self.far_end:
                # (Only match_far scans)
                i = n + 99
            while i < n:
                state = trans[(state << 8) | p[i]]
                if state < 0:
                    break
                i += 1
                a = accept[state]
                if a:
                    last_len = i - start
                    last_acc = a
            if i - start - last_len > 64:
                last_len = self.match_far(start, &last_acc)
            if last_len < 0:
                # Lexical error: skip one character and hand an error token to the parser
                self.first = self.here()
                ch, w = NS["_bad_char"](self.raw, start)
                self.move(start + w)
                self.last = self.here()
                self.kind = 1
                self.value = char_error(self.loc(), ch)
                self.end = start + w
                #@if kept
                if self.skipped is not None:
                    self.skipped._token(self.loc())
                #@end
                return 1
            if last_acc == 1:
                self.move(start + last_len)
                continue
            self.first = self.here()
            self.move(start + last_len)
            #@if contexts
            kind = last_acc
            if last_acc >= special_from:
                done = self.special(last_acc, start, &kind, &last_acc)
                if done == 2:
                    return 1
                if done or kind == 1:
                    continue
            #@end
            self.last = self.here()
            self.end = start + last_len
            #@if contexts
            self.kind = kind
            #@else
            #@- self.kind = last_acc
            #@end
            #@if kept
            if self.skipped is not None or self.kind >= self.d.kinds:
                if self.kind >= self.d.kinds:
                    if self.skipped is not None:
                        self.skipped._add(self.kind, self.between(start, self.off), self.loc())
                    continue
                self.skipped._token(self.loc())
            #@end
            conv = self.d.convs[last_acc]
            if conv is None:
                self.value = None
                #@if contexts
                return kind
                #@else
                #@- return last_acc
                #@end
            if conv is conv_int and last_len <= 18:
                # Digits that fit in 64 bits, or left to _int_of_string
                num = 0
                for i in range(start, start + last_len):
                    if not 48 <= p[i] <= 57:
                        break
                    num = num * 10 + (p[i] - 48)
                else:
                    self.value = num
                    #@if contexts
                    return kind
                    #@else
                    #@- return last_acc
                    #@end
            lexeme = (<const char*>self.r)[start : start + last_len].decode("utf-8", "surrogatepass")
            if conv is conv_str:
                self.value = lexeme
                #@if contexts
                return kind
                #@else
                #@- return last_acc
                #@end
            loc = self.loc()
            try:
                try:
                    self.value = conv(lexeme, loc, self.externs)
                except ActionError as ae:
                    raise host_error(ae, loc) from None
            except ActionError_ as e:
                self.kind = 1
                self.value = action_error(e, loc, py_repr(lexeme))
            return self.kind


# ---------------- Parsing ----------------


cdef class Stack:
    """The parser's stack: the entries e[0..sp]."""

    cdef ty_entry* e
    cdef Py_ssize_t sp, cap

    def __cinit__(self):
        self.sp = -1
        self.cap = 256
        self.e = <ty_entry*>PyMem_Malloc(self.cap * sizeof(ty_entry))
        if self.e == NULL:
            raise MemoryError()

    cdef int grow(self) except -1:
        cdef ty_entry* e = <ty_entry*>PyMem_Realloc(self.e, 2 * self.cap * sizeof(ty_entry))
        if e == NULL:
            raise MemoryError()
        self.e = e
        self.cap *= 2
        return 0

    def __dealloc__(self):
        while self.sp >= 0:
            self.sp -= 1
            ty_free_entry(&self.e[self.sp + 1])
        PyMem_Free(self.e)

#@plain
#-     cdef object env(self, tables, tok, externs, max_depth):
#-         """The persistent Env of the module, for its loops, with this stack."""
#-         cdef Py_ssize_t i
#-         cdef ty_entry* e
#-         states = []
#-         values = []
#-         locs = []
#-         depths = []
#-         for i in range(self.sp + 1):
#-             e = &self.e[i]
#-             if e.loc == NULL:
#-                 e.loc = ty_new_loc_(e.start, e.end)
#-             states.append(e.state)
#-             values.append(<object>e.value)
#-             locs.append(<object>e.loc)
#-             depths.append(e.nested)
#-         return env_of(tables, states, values, locs, tok, externs, depths, max_depth)
#-
#-
#@end
#@fx

cdef bint shiftable(ParseData d, Stack s, int kind) except -1:
    """Whether the parser can shift a terminal after the reductions that it causes, on the states of the stack."""
    # The stack is the first n entries of s, then more
    cdef Py_ssize_t n = s.sp + 1, size, above
    cdef list more = []
    cdef int state, code, p
    while True:
        state = more[len(more) - 1] if more else s.e[n - 1].state
        code = d.action[state * d.nterms + kind]
        if code == NO_ACTION:
            return False
        if code >= -1:
            return True
        p = -code - 2
        size = ty_prod_len[p]
        above = min(size, len(more))
        del more[len(more) - above :]
        n -= size - above
        state = more[len(more) - 1] if more else s.e[n - 1].state
        more.append(d.goto[state * d.nnts + ty_prod_lhs[p]])


#@end
cdef tuple parse(tables, ParseData d, int state, it, externs, max_depth):
    """The module's _fast: the same steps, with the stack in a C array, dense tables, compiled actions,
    and the tokens of a Lexer read without building Tokens."""
    cdef const int* action = d.action
    cdef const int* goto = d.goto
    cdef Py_ssize_t nterms = d.nterms, nnts = d.nnts
    cdef Lexer lx = it if type(it) is Lexer else None
    cdef Stack s = Stack()
    cdef ty_entry* top
    cdef ty_entry* e
    cdef ty_entry new_
    cdef ty_act a
    cdef PyObject* r
    cdef int kind = -1, code, p, n
    cdef const int* default = d.default
    cdef int reducing = d.reducing
    # Whether the next token is read
    cdef bint held = False
    cdef int limit = min(max_depth, 2**31 - 2)
    #@fx
    # Whether it is decided as which terminal it is read, and the token as an entry, for its guards
    cdef bint decided = False
    cdef bint holds
    cdef int at, i, y
    cdef ty_entry g
    #@end
    s.e[0].state = state
    s.e[0].nested = 0
    s.e[0].value = <PyObject*>None
    s.e[0].start = s.e[0].end = (<Loc>NO_LOC).a
    s.e[0].loc = <PyObject*>NO_LOC
    Py_INCREF(None)
    Py_INCREF(NO_LOC)
    s.sp = 0
    a.externs = <PyObject*>externs
    tok = None
    while True:
        if state >= reducing:
            code = -default[state] - 2
        else:
            if not held:
                if lx is not None:
                    kind = lx.advance()
                else:
                    tok = next(it, None)
                    if tok is None:
                        raise Unreachable()
                    kind = ty_kind(tok.kind)
                #@fx
                if kind == 1:
                    return False, None
                decided = not (0 <= kind < nterms and d.bases[kind])
                #@plain
                #- if kind == 1:
                #-     if lx is not None:
                #-         tok = lx.token()
                #-     return False, InputNeeded(s.env(tables, None, externs, max_depth)), tok
                #@end
                held = True
            #@fx
            at = 0 if decided else d.reads[state * d.width + d.bases[kind] - 1]
            if at and d.steps[at]:
                # Its guards, in order
                for i in range(at + 1, at + 1 + d.steps[at]):
                    y = d.steps[i]
                    if y & 1 and not shiftable(d, s, y >> 1):
                        continue
                    if lx is not None:
                        g.value = <PyObject*>lx.value
                        g.start = lx.first
                        g.end = lx.last
                        g.loc = NULL
                    else:
                        value = tok.value
                        loc = tok.loc
                        fill(&g, value, loc)
                    a.rhs = &g
                    a.n = 1
                    a.settle = 0
                    a.depth = 0
                    a.start = g.start
                    a.end = g.end
                    a.loc = g.loc
                    try:
                        holds = run_guard(y >> 1, &a)
                    except (ActionError, ActionError_):
                        return False, None
                    finally:
                        if g.loc == NULL:
                            Py_XDECREF(a.loc)
                    if holds:
                        kind = y >> 1
                        break
                at = 0
            if at:
                # A reduction comes first, whichever way it is read. Then look again
                code = -d.steps[at + 1] - 2
            else:
                decided = True
                code = action[state * nterms + kind] if 0 <= kind < nterms else NO_ACTION
            #@plain
            #- code = action[state * nterms + kind] if 0 <= kind < nterms else NO_ACTION
            #@end
        if code <= -2 and code != NO_ACTION:
            p = -code - 2
            top = &s.e[s.sp]
            if ty_prod_kind[p] == TY_UNIT:
                # The production renames its one symbol: the value and location stay
                state = goto[(top - 1).state * nnts + ty_prod_lhs[p]]
                if state < 0:
                    raise Unreachable()
                top.state = state
                continue
            n = ty_prod_len[p]
            a.rhs = top - n + 1
            a.n = n
            a.settle = ty_prod_settle[p]
            a.depth = 0
            a.end = top.end
            a.start = ty_start_of(a.rhs, n) if n else top.end
            a.loc = NULL
            new_.nested = ty_nested(p, a.rhs)
            if ty_prod_kind[p] == TY_FUNC or new_.nested > limit:
                try:
                    if new_.nested > limit:
                        raise nested_too_deep(max_depth, <object>ty_act_loc(&a))
                    r = run_action(p, &a)
                #@fx
                except (ActionError, ActionError_):
                    Py_XDECREF(a.loc)
                    return False, None
                #@plain
                #- except (ActionError, ActionError_) as ex:
                #-     r = ty_act_loc(&a)
                #-     rloc = <object>r
                #-     Py_XDECREF(r)
                #-     info = action_error(ex, rloc)
                #-     if held and lx is not None:
                #-         tok = lx.token()
                #-     return False, HandlingError(s.env(tables, tok if held else None, externs, max_depth), info, info, n, p, False), None
                #@end
                except:
                    Py_XDECREF(a.loc)
                    raise
            else:
                r = ty_simple(p, &a)
            new_.value = r
            new_.loc = a.loc
            new_.start = a.start
            new_.end = a.end
            s.sp -= n
            e = a.rhs
            while e <= top:
                ty_free_entry(e)
                e += 1
            state = goto[s.e[s.sp].state * nnts + ty_prod_lhs[p]]
            new_.state = state
            if s.sp + 1 == s.cap:
                s.grow()
            s.sp += 1
            s.e[s.sp] = new_
            if state < 0:
                raise Unreachable()
        elif code >= 0:
            # Shift
            state = code
            if s.sp + 1 == s.cap:
                s.grow()
            e = &s.e[s.sp + 1]
            if lx is not None:
                e.value = <PyObject*>lx.value
                e.start = lx.first
                e.end = lx.last
                e.loc = NULL
            else:
                value = tok.value
                loc = tok.loc
                fill(e, value, loc)
                Py_INCREF(loc)
            e.state = code
            e.nested = 0
            Py_INCREF(<object>e.value)
            s.sp += 1
            held = False
        elif code == -1:
            #@fx
            return True, <object>s.e[s.sp].value
            #@plain
            #- return True, <object>s.e[s.sp].value, None
            #@end
        else:
            #@fx
            return False, None
            #@plain
            #- if lx is not None:
            #-     tok = lx.token()
            #- elif not 0 <= kind < nterms:
            #-     return False, InputNeeded(s.env(tables, None, externs, max_depth)), NS["_known"](tables, tok)
            #- return False, decide(s.env(tables, tok, externs, max_depth)), None
            #@end
