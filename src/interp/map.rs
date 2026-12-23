//! The persistent maps of the interpreter (`Map<K, V>` in specs).

use std::rc::Rc;

/// A persistent map (`Map<K, V>` in the spec): `set` and `remove` return a new map and leave this
/// one unchanged. The versions of a map share one `HashMap`: the newest holds it, and each older
/// one holds the change that turns it back into that version. Using an older version moves the
/// `HashMap` back to it ("rerooting"), so the usual use, where only the newest version is used,
/// costs a `HashMap` operation.
pub struct Map<K, V>(Rc<std::cell::RefCell<TyMapNode<K, V>>>);

enum TyMapNode<K, V> {
    Root(std::collections::HashMap<K, V>),
    /// This version is the next one with the key bound to the value (or absent: `None`)
    Diff(K, Option<V>, Map<K, V>),
}

impl<K, V> Clone for Map<K, V> {
    fn clone(&self) -> Self {
        Map(self.0.clone())
    }
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> Default for Map<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Clone + Eq + std::hash::Hash, V: Clone> Map<K, V> {
    /// The empty map.
    pub fn new() -> Self {
        Map(Rc::new(std::cell::RefCell::new(TyMapNode::Root(std::collections::HashMap::new()))))
    }

    fn take(&self) -> TyMapNode<K, V> {
        std::mem::replace(&mut *self.0.borrow_mut(), TyMapNode::Root(std::collections::HashMap::new()))
    }

    /// Make this version the one that holds the data.
    fn reroot(&self) {
        let mut path = Vec::new();
        let mut n = self.clone();
        loop {
            let next = match &*n.0.borrow() {
                TyMapNode::Root(_) => None,
                TyMapNode::Diff(_, _, next) => Some(next.clone()),
            };
            match next {
                None => break,
                Some(next) => {
                    path.push(n);
                    n = next;
                }
            }
        }
        for v in path.into_iter().rev() {
            let TyMapNode::Diff(k, old, next) = v.take() else { unreachable!() };
            let TyMapNode::Root(mut d) = next.take() else { unreachable!() };
            let cur = match old {
                Some(o) => d.insert(k.clone(), o),
                None => d.remove(&k),
            };
            *next.0.borrow_mut() = TyMapNode::Diff(k, cur, v.clone());
            *v.0.borrow_mut() = TyMapNode::Root(d);
        }
    }

    fn with_data<R>(&self, f: impl FnOnce(&std::collections::HashMap<K, V>) -> R) -> R {
        self.reroot();
        match &*self.0.borrow() {
            TyMapNode::Root(d) => f(d),
            TyMapNode::Diff(..) => unreachable!(),
        }
    }

    /// The value of `k`.
    pub fn get(&self, k: &K) -> Option<V> {
        self.with_data(|d| d.get(k).cloned())
    }

    fn with(&self, k: K, v: Option<V>) -> Self {
        self.reroot();
        let TyMapNode::Root(mut d) = self.take() else { unreachable!() };
        let old = match v {
            Some(v) => d.insert(k.clone(), v),
            None => d.remove(&k),
        };
        let n = Map(Rc::new(std::cell::RefCell::new(TyMapNode::Root(d))));
        *self.0.borrow_mut() = TyMapNode::Diff(k, old, n.clone());
        n
    }

    /// The map with `k` bound to `v`.
    pub fn set(&self, k: K, v: V) -> Self {
        self.with(k, Some(v))
    }

    /// The map without `k`.
    pub fn remove(&self, k: &K) -> Self {
        if self.with_data(|d| d.contains_key(k)) { self.with(k.clone(), None) } else { self.clone() }
    }

    pub fn len(&self) -> usize {
        self.with_data(|d| d.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The entries, in key order.
    pub fn entries(&self) -> Vec<(K, V)>
    where
        K: Ord,
    {
        let mut es: Vec<(K, V)> = self.with_data(|d| d.iter().map(|(k, v)| (k.clone(), v.clone())).collect());
        es.sort_by(|a, b| a.0.cmp(&b.0));
        es
    }
}

impl<K: Clone + Eq + std::hash::Hash + Ord + std::fmt::Debug, V: Clone + std::fmt::Debug> std::fmt::Debug for Map<K, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_map().entries(self.entries()).finish()
    }
}
