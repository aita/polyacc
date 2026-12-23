    // -----------------------------------------------------------------------
    // polyacc arena runtime (Rust): the arena, the values the parser keeps on its stack, lists,
    // strings and maps in the arena, and the conversions to and from the owned types.
    // Generated code; do not edit.
    // -----------------------------------------------------------------------

    use std::any::TypeId;
    use std::cell::Cell;
    use std::marker::PhantomData;
    use std::mem::{align_of, size_of, MaybeUninit};

    /// A bump allocator. Everything a parse builds (`parse_<start>_in`) lives in it and is freed
    /// at once when it is dropped or `reset`. It may hold the results of several parses; nothing
    /// in it needs `Drop` (only `Copy` values are stored).
    pub struct Arena {
        ptr: Cell<*mut u8>,
        end: Cell<*mut u8>,
        /// Every chunk: start and size (all aligned to TY_ARENA_ALIGN); the current one is last
        chunks: std::cell::RefCell<Vec<(*mut u8, usize)>>,
        /// Bytes handed out, for `allocated_bytes`
        used: Cell<usize>,
        /// The last lists made by `prepend`, which finds them by their start, and the one to
        /// forget next
        stacks: [Cell<TyStack>; 8],
        next_stack: Cell<usize>,
    }

    /// A list made by `Arena::prepend`: where it starts (a pointer into its chunk, for all of it),
    /// how many bytes are free in front of it, and how many elements were prepended in a row to make
    /// it
    #[derive(Clone, Copy)]
    struct TyStack {
        low: *mut u8,
        room: usize,
        run: usize,
    }

    const TY_NO_STACK: TyStack = TyStack { low: std::ptr::null_mut(), room: 0, run: 0 };

    const TY_ARENA_ALIGN: usize = 16;
    const TY_ARENA_FIRST: usize = 64 * 1024;

    impl Default for Arena {
        fn default() -> Self {
            Self::new()
        }
    }

    impl Arena {
        /// An empty arena (it allocates its first chunk when first used).
        pub fn new() -> Self {
            Arena {
                ptr: Cell::new(std::ptr::null_mut()),
                end: Cell::new(std::ptr::null_mut()),
                chunks: Default::default(),
                used: Cell::new(0),
                stacks: [const { Cell::new(TY_NO_STACK) }; 8],
                next_stack: Cell::new(0),
            }
        }

        /// Free everything allocated so far, keeping the largest chunk for the next parses. The
        /// borrow checker ensures that no value from the arena is still in use.
        pub fn reset(&mut self) {
            let chunks = self.chunks.get_mut();
            if let Some(&last) = chunks.last() {
                for &(p, n) in &chunks[..chunks.len() - 1] {
                    unsafe { std::alloc::dealloc(p, std::alloc::Layout::from_size_align_unchecked(n, TY_ARENA_ALIGN)) };
                }
                chunks.clear();
                chunks.push(last);
                self.ptr.set(last.0);
                self.end.set(unsafe { last.0.add(last.1) });
            }
            self.used.set(0);
            for s in &self.stacks {
                s.set(TY_NO_STACK);
            }
        }

        /// The number of bytes allocated in the arena (not counting the unused end of chunks).
        pub fn allocated_bytes(&self) -> usize {
            self.used.get()
        }

        #[inline]
        fn alloc_raw(&self, size: usize, align: usize) -> *mut u8 {
            let p = self.ptr.get();
            let addr = p as usize;
            let start = (addr + align - 1) & !(align - 1);
            if !p.is_null() && start + size <= self.end.get() as usize {
                let r = unsafe { p.add(start - addr) };
                self.ptr.set(unsafe { r.add(size) });
                self.used.set(self.used.get() + size);
                return r;
            }
            self.grow(size, align)
        }

        #[cold]
        fn grow(&self, size: usize, align: usize) -> *mut u8 {
            let last = self.chunks.borrow().last().map_or(TY_ARENA_FIRST / 2, |c| c.1);
            let n = (last * 2).max(size + align).next_multiple_of(TY_ARENA_ALIGN);
            let layout = std::alloc::Layout::from_size_align(n, TY_ARENA_ALIGN).expect("polyacc: arena chunk too large");
            let c = unsafe { std::alloc::alloc(layout) };
            if c.is_null() {
                std::alloc::handle_alloc_error(layout);
            }
            self.chunks.borrow_mut().push((c, n));
            self.ptr.set(c);
            self.end.set(unsafe { c.add(n) });
            self.alloc_raw(size, align)
        }

        /// Move `v` into the arena.
        #[inline]
        pub fn alloc<T: Copy>(&self, v: T) -> &T {
            let p = self.alloc_raw(size_of::<T>(), align_of::<T>()) as *mut T;
            unsafe {
                p.write(v);
                &*p
            }
        }

        /// A copy of `s` in the arena.
        pub fn alloc_slice<T: Copy>(&self, s: &[T]) -> &[T] {
            if s.is_empty() {
                return &[];
            }
            let p = self.alloc_raw(std::mem::size_of_val(s), align_of::<T>()) as *mut T;
            unsafe {
                std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
                std::slice::from_raw_parts(p, s.len())
            }
        }

        /// A slice of `n` values in the arena: `f(i)` for each index, in order.
        #[inline]
        pub fn alloc_slice_with<T: Copy>(&self, n: usize, mut f: impl FnMut(usize) -> T) -> &[T] {
            if n == 0 {
                return &[];
            }
            let size = size_of::<T>().checked_mul(n).expect("polyacc: slice too large");
            let p = self.alloc_raw(size, align_of::<T>()) as *mut T;
            unsafe {
                for i in 0..n {
                    p.add(i).write(f(i));
                }
                std::slice::from_raw_parts(p, n)
            }
        }

        /// The list of `h` and the elements of `rest`. A list may be used as a stack, which grows at
        /// its front. So when `rest` is the newest list in memory that this function gave out, and
        /// there is room in front of it, `h` goes there and the lists share the elements. Otherwise
        /// the elements are copied. A copy has room for twice as many elements as were prepended in
        /// a row before (none for the first), so that other lists carry none, and at most for as many
        /// as it has, so that a stack takes amortized constant time. Lists of fewer than 8 elements
        /// are always copied. Every element is written once: older lists never change.
        #[inline]
        fn prepend<T: Copy>(&self, h: T, rest: &[T]) -> &[T] {
            if rest.len() < 8 || size_of::<T>() == 0 {
                return self.alloc_slice_with(rest.len() + 1, |i| if i == 0 { h } else { rest[i - 1] });
            }
            self.push(h, rest)
        }

        fn push<T: Copy>(&self, h: T, rest: &[T]) -> &[T] {
            let (n, start) = (rest.len(), rest.as_ptr() as *const u8);
            let known = self.stacks.iter().find(|s| std::ptr::eq(s.get().low, start));
            let TyStack { low, room, run } = known.map_or(TY_NO_STACK, |s| s.get());
            if room >= size_of::<T>() {
                // Safety: `rest` starts at `low`, so it is in the arena, and `low` may access its
                // whole chunk. No reference covers the bytes in front of it: they were left free when
                // the memory was allocated, and from here on they are not.
                unsafe {
                    let p = (low as *mut T).sub(1);
                    p.write(h);
                    known.unwrap().set(TyStack { low: p as *mut u8, room: room - size_of::<T>(), run: run + 1 });
                    return std::slice::from_raw_parts(p, n + 1);
                }
            }
            let room = (2 * run).min(n);
            let size = size_of::<T>().checked_mul(room + 1 + n).expect("polyacc: slice too large");
            let p = self.alloc_raw(size, align_of::<T>()) as *mut T;
            let s = known.unwrap_or_else(|| {
                let i = self.next_stack.get();
                self.next_stack.set((i + 1) % self.stacks.len());
                &self.stacks[i]
            });
            unsafe {
                let p = p.add(room);
                p.write(h);
                std::ptr::copy_nonoverlapping(rest.as_ptr(), p.add(1), n);
                s.set(TyStack { low: p as *mut u8, room: room * size_of::<T>(), run: run + 1 });
                std::slice::from_raw_parts(p, n + 1)
            }
        }

        /// A copy of `s` in the arena.
        pub fn alloc_str(&self, s: &str) -> &str {
            unsafe { std::str::from_utf8_unchecked(self.alloc_slice(s.as_bytes())) }
        }
    }

    impl Drop for Arena {
        fn drop(&mut self) {
            for &(p, n) in self.chunks.get_mut().iter() {
                unsafe { std::alloc::dealloc(p, std::alloc::Layout::from_size_align_unchecked(n, TY_ARENA_ALIGN)) };
            }
        }
    }

    impl fmt::Debug for Arena {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "Arena({} bytes)", self.allocated_bytes())
        }
    }

    /// The values that can be kept in the arena and on the parser's stack (`Value`): every arena
    /// type of the spec (they are all `Copy` and need no `Drop`). `Static` is the same type with
    /// `'static` for `'a`; it identifies the type in `Value::get`.
    ///
    /// # Safety
    ///
    /// `Static` must be `Self` with `'static` for `'a`, and no other implementing type may have
    /// the same `Static` (`Value::get` reads a value as any type with its `Static`).
    pub unsafe trait ArenaValue<'a>: Copy + 'a {
        type Static: 'static;
    }

    macro_rules! ty_arena_plain {
        ($($t:ty),*) => {
            $(unsafe impl<'a> ArenaValue<'a> for $t {
                type Static = $t;
            })*
        };
    }
    ty_arena_plain!(i64, f64, bool, (), usize, Loc);

    unsafe impl<'a> ArenaValue<'a> for &'a str {
        type Static = &'static str;
    }

    unsafe impl<'a, T: ArenaValue<'a>> ArenaValue<'a> for &'a [T] {
        type Static = &'static [T::Static];
    }

    unsafe impl<'a, T: ArenaValue<'a>> ArenaValue<'a> for Option<T> {
        type Static = Option<T::Static>;
    }

    macro_rules! ty_arena_tuple {
        ($($t:ident),+) => {
            unsafe impl<'a, $($t: ArenaValue<'a>),+> ArenaValue<'a> for ($($t,)+) {
                type Static = ($($t::Static,)+);
            }
        };
    }
    ty_arena_tuple!(A);
    ty_arena_tuple!(A, B);
    ty_arena_tuple!(A, B, C);
    ty_arena_tuple!(A, B, C, D);
    ty_arena_tuple!(A, B, C, D, E);
    ty_arena_tuple!(A, B, C, D, E, F);
    ty_arena_tuple!(A, B, C, D, E, F, G);
    ty_arena_tuple!(A, B, C, D, E, F, G, H);

    fn ty_type_id<T: 'static>() -> TypeId {
        TypeId::of::<T>()
    }

    /// A value on the parser's stack (`Element::value`, `Checkpoint::Accepted`): a value of any
    /// arena type, kept inline when it fits in two words and in the arena otherwise. `get` reads
    /// it back as the type it was made with.
    #[derive(Clone, Copy)]
    pub struct Value<'a> {
        w: MaybeUninit<[usize; 2]>,
        id: fn() -> TypeId,
        _p: PhantomData<&'a ()>,
    }

    impl<'a> Value<'a> {
        #[inline(always)]
        fn inline<T>() -> bool {
            size_of::<T>() <= size_of::<[usize; 2]>() && align_of::<T>() <= align_of::<usize>()
        }

        /// `v` as a value on the stack (in `a` if it does not fit inline).
        #[inline]
        pub fn new<T: ArenaValue<'a>>(a: &'a Arena, v: T) -> Self {
            let mut w = MaybeUninit::<[usize; 2]>::uninit();
            unsafe {
                if Self::inline::<T>() {
                    (w.as_mut_ptr() as *mut T).write(v);
                } else {
                    (w.as_mut_ptr() as *mut *const T).write(a.alloc(v) as *const T);
                }
            }
            Value { w, id: ty_type_id::<T::Static>, _p: PhantomData }
        }

        /// The unit value `()`.
        pub fn unit() -> Self {
            Value { w: MaybeUninit::uninit(), id: ty_type_id::<()>, _p: PhantomData }
        }

        /// Whether the value has type `T`.
        pub fn is<T: ArenaValue<'a>>(&self) -> bool {
            (self.id)() == TypeId::of::<T::Static>()
        }

        /// The value, if it has type `T`.
        pub fn get<T: ArenaValue<'a>>(&self) -> Option<T> {
            if self.is::<T>() {
                Some(unsafe { self.get_unchecked() })
            } else {
                None
            }
        }

        /// The value as `T`, which must be its type.
        #[inline]
        unsafe fn get_unchecked<T: ArenaValue<'a>>(&self) -> T {
            if Self::inline::<T>() {
                (self.w.as_ptr() as *const T).read()
            } else {
                *(self.w.as_ptr() as *const *const T).read()
            }
        }
    }

    impl fmt::Debug for Value<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("Value(..)")
        }
    }

    /// The value of a stack entry. The generated actions read their right-hand sides with the
    /// types the grammar gives them, so the type is right (checked with debug assertions).
    #[inline(always)]
    pub(super) fn ty_get<'a, T: ArenaValue<'a>>(v: &Value<'a>) -> T {
        debug_assert!(v.is::<T>(), "polyacc: unexpected value type on the stack: expected {}", std::any::type_name::<T>());
        unsafe { v.get_unchecked() }
    }

    /// A token of the arena tier (`tokenize_in`): its text borrows from the input.
    pub type Token<'a> = TyToken<'a>;

    /// The value of the spec type `SyntaxError` in the arena (the value of the `error` symbol).
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SyntaxError<'a> {
        pub loc: Loc,
        pub message: &'a str,
        pub expected: &'a [&'a str],
        pub found: &'a str,
    }

    unsafe impl<'a> ArenaValue<'a> for SyntaxError<'a> {
        type Static = SyntaxError<'static>;
    }

    impl<'a> SyntaxError<'a> {
        /// A copy of the error in the arena.
        pub fn new_in(a: &'a Arena, e: &super::SyntaxError) -> Self {
            SyntaxError {
                loc: e.loc,
                message: a.alloc_str(&e.message),
                expected: a.alloc_slice_with(e.expected.len(), |i| a.alloc_str(&e.expected[i])),
                found: a.alloc_str(&e.found),
            }
        }

        /// The error as an owned value.
        pub fn to_owned(&self) -> super::SyntaxError {
            self.to_owned_value()
        }
    }

    impl fmt::Display for SyntaxError<'_> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}: {}", self.loc.start, self.message)
        }
    }

    impl Sexp for SyntaxError<'_> {
        fn sexp(&self) -> String {
            ty_sexp_record(
                "SyntaxError",
                &[
                    format!(":loc {}", self.loc.sexp()),
                    format!(":message {}", self.message.sexp()),
                    format!(":expected {}", self.expected.sexp()),
                    format!(":found {}", self.found.sexp()),
                ],
            )
        }
    }

    // ---------------- Conversions between the tiers ----------------

    /// A deep copy of an arena value as the owned value of the same spec type (`Rc` nodes,
    /// `Rc<[T]>` lists, `String`s), which outlives the arena.
    pub trait ToOwnedValue {
        type Owned;
        fn to_owned_value(&self) -> Self::Owned;
    }

    /// A copy of an owned value in an arena (the inverse of `ToOwnedValue`).
    pub trait ToArena {
        type In<'a>: Copy + 'a
        where
            Self: 'a;
        fn to_arena<'a>(&self, a: &'a Arena) -> Self::In<'a>;
    }

    macro_rules! ty_conv_plain {
        ($($t:ty),*) => {
            $(impl ToOwnedValue for $t {
                type Owned = $t;
                #[inline]
                fn to_owned_value(&self) -> $t {
                    *self
                }
            }
            impl ToArena for $t {
                type In<'a> = $t;
                #[inline]
                fn to_arena<'a>(&self, _a: &'a Arena) -> $t {
                    *self
                }
            })*
        };
    }
    ty_conv_plain!(i64, f64, bool, (), Loc);

    impl ToOwnedValue for &str {
        type Owned = String;
        fn to_owned_value(&self) -> String {
            self.to_string()
        }
    }

    impl ToArena for String {
        type In<'a> = &'a str;
        fn to_arena<'a>(&self, a: &'a Arena) -> &'a str {
            a.alloc_str(self)
        }
    }

    impl<T: ToOwnedValue> ToOwnedValue for &[T] {
        type Owned = Rc<[T::Owned]>;
        fn to_owned_value(&self) -> Rc<[T::Owned]> {
            self.iter().map(|x| x.to_owned_value()).collect()
        }
    }

    impl<T: ToArena> ToArena for Rc<[T]> {
        type In<'a> = &'a [T::In<'a>] where T: 'a;
        fn to_arena<'a>(&self, a: &'a Arena) -> &'a [T::In<'a>] {
            a.alloc_slice_with(self.len(), |i| self[i].to_arena(a))
        }
    }

    impl<T: ToOwnedValue> ToOwnedValue for Option<T> {
        type Owned = Option<T::Owned>;
        fn to_owned_value(&self) -> Option<T::Owned> {
            self.as_ref().map(|x| x.to_owned_value())
        }
    }

    impl<T: ToArena> ToArena for Option<T> {
        type In<'a> = Option<T::In<'a>> where T: 'a;
        fn to_arena<'a>(&self, a: &'a Arena) -> Option<T::In<'a>> {
            self.as_ref().map(|x| x.to_arena(a))
        }
    }

    macro_rules! ty_conv_tuple {
        ($($t:ident $i:tt),+) => {
            impl<$($t: ToOwnedValue),+> ToOwnedValue for ($($t,)+) {
                type Owned = ($($t::Owned,)+);
                fn to_owned_value(&self) -> Self::Owned {
                    ($(self.$i.to_owned_value(),)+)
                }
            }
            impl<$($t: ToArena),+> ToArena for ($($t,)+) {
                type In<'a> = ($($t::In<'a>,)+) where Self: 'a;
                fn to_arena<'a>(&self, a: &'a Arena) -> Self::In<'a> {
                    ($(self.$i.to_arena(a),)+)
                }
            }
        };
    }
    ty_conv_tuple!(A 0);
    ty_conv_tuple!(A 0, B 1);
    ty_conv_tuple!(A 0, B 1, C 2);
    ty_conv_tuple!(A 0, B 1, C 2, D 3);
    ty_conv_tuple!(A 0, B 1, C 2, D 3, E 4);
    ty_conv_tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
    ty_conv_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
    ty_conv_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);

    impl ToOwnedValue for SyntaxError<'_> {
        type Owned = super::SyntaxError;
        fn to_owned_value(&self) -> super::SyntaxError {
            super::SyntaxError {
                loc: self.loc,
                message: self.message.to_string(),
                expected: self.expected.iter().map(|x| x.to_string()).collect(),
                found: self.found.to_string(),
            }
        }
    }

    impl ToArena for super::SyntaxError {
        type In<'a> = SyntaxError<'a>;
        fn to_arena<'a>(&self, a: &'a Arena) -> SyntaxError<'a> {
            SyntaxError::new_in(a, self)
        }
    }

    // ---------------- Persistent maps ----------------

    /// A persistent map in the arena (`Map<K, V>` in the spec): `set` and `remove` return a new
    /// map and leave this one unchanged, sharing all but O(log n) nodes with it (an AVL tree).
    /// Keys are kept in order (`Ord`), the order of `to_sexp`.
    pub struct Map<'a, K, V> {
        root: Option<&'a TyMapNode<'a, K, V>>,
    }

    struct TyMapNode<'a, K, V> {
        k: K,
        v: V,
        height: u32,
        size: usize,
        left: Option<&'a TyMapNode<'a, K, V>>,
        right: Option<&'a TyMapNode<'a, K, V>>,
    }

    impl<K: Copy, V: Copy> Clone for TyMapNode<'_, K, V> {
        fn clone(&self) -> Self {
            *self
        }
    }

    impl<K: Copy, V: Copy> Copy for TyMapNode<'_, K, V> {}

    impl<K, V> Clone for Map<'_, K, V> {
        fn clone(&self) -> Self {
            *self
        }
    }

    impl<K, V> Copy for Map<'_, K, V> {}

    unsafe impl<'a, K: ArenaValue<'a>, V: ArenaValue<'a>> ArenaValue<'a> for Map<'a, K, V> {
        type Static = Map<'static, K::Static, V::Static>;
    }

    impl<K, V> Default for Map<'_, K, V> {
        fn default() -> Self {
            Map { root: None }
        }
    }

    type TyMapLink<'a, K, V> = Option<&'a TyMapNode<'a, K, V>>;

    fn ty_map_h<K, V>(n: TyMapLink<'_, K, V>) -> u32 {
        n.map_or(0, |n| n.height)
    }

    fn ty_map_n<K, V>(n: TyMapLink<'_, K, V>) -> usize {
        n.map_or(0, |n| n.size)
    }

    impl<'a, K: Copy + Ord + 'a, V: Copy + 'a> Map<'a, K, V> {
        /// The empty map.
        pub fn new() -> Self {
            Map { root: None }
        }

        pub fn len(&self) -> usize {
            ty_map_n(self.root)
        }

        pub fn is_empty(&self) -> bool {
            self.root.is_none()
        }

        /// The value of `k`.
        pub fn get(&self, k: &K) -> Option<V> {
            let mut n = self.root;
            while let Some(x) = n {
                match k.cmp(&x.k) {
                    std::cmp::Ordering::Less => n = x.left,
                    std::cmp::Ordering::Greater => n = x.right,
                    std::cmp::Ordering::Equal => return Some(x.v),
                }
            }
            None
        }

        fn mk(a: &'a Arena, k: K, v: V, left: TyMapLink<'a, K, V>, right: TyMapLink<'a, K, V>) -> &'a TyMapNode<'a, K, V> {
            a.alloc(TyMapNode { k, v, height: ty_map_h(left).max(ty_map_h(right)) + 1, size: ty_map_n(left) + ty_map_n(right) + 1, left, right })
        }

        /// A node over `l`, (k, v), `r` whose heights differ by at most 2, rebalanced
        fn bal(a: &'a Arena, k: K, v: V, l: TyMapLink<'a, K, V>, r: TyMapLink<'a, K, V>) -> &'a TyMapNode<'a, K, V> {
            let (hl, hr) = (ty_map_h(l), ty_map_h(r));
            if hl > hr + 1 {
                let l = l.unwrap();
                if ty_map_h(l.left) >= ty_map_h(l.right) {
                    Self::mk(a, l.k, l.v, l.left, Some(Self::mk(a, k, v, l.right, r)))
                } else {
                    let lr = l.right.unwrap();
                    Self::mk(a, lr.k, lr.v, Some(Self::mk(a, l.k, l.v, l.left, lr.left)), Some(Self::mk(a, k, v, lr.right, r)))
                }
            } else if hr > hl + 1 {
                let r = r.unwrap();
                if ty_map_h(r.right) >= ty_map_h(r.left) {
                    Self::mk(a, r.k, r.v, Some(Self::mk(a, k, v, l, r.left)), r.right)
                } else {
                    let rl = r.left.unwrap();
                    Self::mk(a, rl.k, rl.v, Some(Self::mk(a, k, v, l, rl.left)), Some(Self::mk(a, r.k, r.v, rl.right, r.right)))
                }
            } else {
                Self::mk(a, k, v, l, r)
            }
        }

        fn add(a: &'a Arena, n: TyMapLink<'a, K, V>, k: K, v: V) -> &'a TyMapNode<'a, K, V> {
            match n {
                None => Self::mk(a, k, v, None, None),
                Some(x) => match k.cmp(&x.k) {
                    std::cmp::Ordering::Less => Self::bal(a, x.k, x.v, Some(Self::add(a, x.left, k, v)), x.right),
                    std::cmp::Ordering::Greater => Self::bal(a, x.k, x.v, x.left, Some(Self::add(a, x.right, k, v))),
                    std::cmp::Ordering::Equal => Self::mk(a, k, v, x.left, x.right),
                },
            }
        }

        /// `n` without its smallest entry, and that entry
        fn remove_min(a: &'a Arena, n: &'a TyMapNode<'a, K, V>) -> (TyMapLink<'a, K, V>, K, V) {
            match n.left {
                None => (n.right, n.k, n.v),
                Some(l) => {
                    let (l2, k, v) = Self::remove_min(a, l);
                    (Some(Self::bal(a, n.k, n.v, l2, n.right)), k, v)
                }
            }
        }

        fn del(a: &'a Arena, n: TyMapLink<'a, K, V>, k: &K) -> TyMapLink<'a, K, V> {
            let x = n?;
            Some(match k.cmp(&x.k) {
                std::cmp::Ordering::Less => Self::bal(a, x.k, x.v, Self::del(a, x.left, k), x.right),
                std::cmp::Ordering::Greater => Self::bal(a, x.k, x.v, x.left, Self::del(a, x.right, k)),
                std::cmp::Ordering::Equal => match (x.left, x.right) {
                    (None, r) => return r,
                    (l, None) => return l,
                    (l, Some(r)) => {
                        let (r2, mk, mv) = Self::remove_min(a, r);
                        Self::bal(a, mk, mv, l, r2)
                    }
                },
            })
        }

        /// The map with `k` bound to `v` (allocated in `a`).
        pub fn set(&self, a: &'a Arena, k: K, v: V) -> Self {
            Map { root: Some(Self::add(a, self.root, k, v)) }
        }

        /// The map without `k` (allocated in `a`).
        pub fn remove(&self, a: &'a Arena, k: &K) -> Self {
            if self.get(k).is_none() {
                return *self;
            }
            Map { root: Self::del(a, self.root, k) }
        }

        /// The entries, in key order.
        pub fn entries(&self) -> Vec<(K, V)> {
            fn walk<'a, K: Copy, V: Copy>(n: TyMapLink<'a, K, V>, out: &mut Vec<(K, V)>) {
                if let Some(x) = n {
                    walk(x.left, out);
                    out.push((x.k, x.v));
                    walk(x.right, out);
                }
            }
            let mut out = Vec::with_capacity(self.len());
            walk(self.root, &mut out);
            out
        }
    }

    impl<'a, K: Copy + Ord + 'a, V: Copy + PartialEq + 'a> PartialEq for Map<'a, K, V> {
        fn eq(&self, other: &Self) -> bool {
            self.len() == other.len() && self.entries().iter().zip(other.entries().iter()).all(|(x, y)| x.0 == y.0 && x.1 == y.1)
        }
    }

    impl<'a, K: Copy + Ord + fmt::Debug + 'a, V: Copy + fmt::Debug + 'a> fmt::Debug for Map<'a, K, V> {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_map().entries(self.entries()).finish()
        }
    }

    impl<'a, K: Copy + Ord + Sexp + 'a, V: Copy + Sexp + 'a> Sexp for Map<'a, K, V> {
        fn sexp(&self) -> String {
            let mut s = String::from("(Map");
            for (k, v) in self.entries() {
                s.push_str(&format!(" ({} {})", k.sexp(), v.sexp()));
            }
            s.push(')');
            s
        }
    }

    impl<'a, K: Copy + Ord + ToOwnedValue + 'a, V: Copy + ToOwnedValue + 'a> ToOwnedValue for Map<'a, K, V>
    where
        K::Owned: Clone + Eq + std::hash::Hash,
        V::Owned: Clone,
    {
        type Owned = super::Map<K::Owned, V::Owned>;
        fn to_owned_value(&self) -> Self::Owned {
            let mut m = super::Map::new();
            for (k, v) in self.entries() {
                m = m.set(k.to_owned_value(), v.to_owned_value());
            }
            m
        }
    }

    impl<K: ToArena + Clone + Eq + std::hash::Hash + Ord, V: ToArena + Clone> ToArena for super::Map<K, V>
    where
        for<'b> K::In<'b>: Ord,
    {
        type In<'a> = Map<'a, K::In<'a>, V::In<'a>> where Self: 'a;
        fn to_arena<'a>(&self, a: &'a Arena) -> Self::In<'a> {
            let mut m = Map::new();
            for (k, v) in self.entries() {
                m = m.set(a, k.to_arena(a), v.to_arena(a));
            }
            m
        }
    }

    // ---------------- Lists and strings in actions ----------------

    #[inline]
    pub(super) fn ty_cons<'a, T: Copy>(a: &'a Arena, h: T, t: &[T]) -> &'a [T] {
        a.prepend(h, t)
    }

    pub(super) fn ty_append<'a, T: Copy>(a: &'a Arena, x: &'a [T], y: &'a [T]) -> &'a [T] {
        if x.is_empty() {
            return y;
        }
        if y.is_empty() {
            return x;
        }
        a.alloc_slice_with(x.len() + y.len(), |i| if i < x.len() { x[i] } else { y[i - x.len()] })
    }

    pub(super) fn ty_rev<'a, T: Copy>(a: &'a Arena, x: &[T]) -> &'a [T] {
        a.alloc_slice_with(x.len(), |i| x[x.len() - 1 - i])
    }

    /// The strings joined (one of them as is if the others are empty)
    pub(super) fn ty_concat<'a>(a: &'a Arena, parts: &[&'a str]) -> &'a str {
        let mut nonempty = parts.iter().filter(|s| !s.is_empty());
        match (nonempty.next(), nonempty.next()) {
            (None, _) => "",
            (Some(s), None) => s,
            _ => {
                let n: usize = parts.iter().map(|s| s.len()).sum();
                let p = a.alloc_raw(n, 1);
                let mut i = 0;
                for s in parts {
                    unsafe { std::ptr::copy_nonoverlapping(s.as_ptr(), p.add(i), s.len()) };
                    i += s.len();
                }
                unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(p, n)) }
            }
        }
    }

    pub(super) fn ty_int_str(a: &Arena, n: i64) -> &str {
        a.alloc_str(&n.to_string())
    }

    /// The characters of s, each a slice of it
    pub(super) fn ty_chars<'a>(a: &'a Arena, s: &'a str) -> &'a [&'a str] {
        let mut it = s.char_indices();
        a.alloc_slice_with(s.chars().count(), |_| {
            let (i, c) = it.next().unwrap();
            &s[i..i + c.len_utf8()]
        })
    }

    pub(super) fn ty_char_code(s: &str) -> i64 {
        s.chars().next().map_or(-1, |c| c as i64)
    }

    pub(super) fn ty_char_of(a: &Arena, n: i64) -> &str {
        let c = u32::try_from(n).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}');
        a.alloc_str(c.encode_utf8(&mut [0; 4]))
    }

    // ---------------- Actions for EBNF expansions ----------------

    /// A list under construction: a reversed linked list in the arena
    #[derive(Clone, Copy)]
    pub(super) struct TyBuilder<'a> {
        head: Value<'a>,
        tail: Option<&'a TyBuilder<'a>>,
        len: usize,
    }

    unsafe impl<'a> ArenaValue<'a> for &'a TyBuilder<'a> {
        type Static = &'static TyBuilder<'static>;
    }

    pub(super) fn ty_m_unit<'a>(_v: &[Value<'a>], _l: &[Loc], _loc: Loc, _cx: TyCx<'a>) -> TyResult<Value<'a>> {
        Ok(Value::unit())
    }

    pub(super) fn ty_m_first<'a>(v: &[Value<'a>], _l: &[Loc], _loc: Loc, _cx: TyCx<'a>) -> TyResult<Value<'a>> {
        Ok(v[0])
    }

    pub(super) fn ty_m_nil<'a>(_v: &[Value<'a>], _l: &[Loc], _loc: Loc, cx: TyCx<'a>) -> TyResult<Value<'a>> {
        Ok(Value::new(cx.a, None::<&'a TyBuilder<'a>>))
    }

    pub(super) fn ty_m_single<'a>(v: &[Value<'a>], _l: &[Loc], _loc: Loc, cx: TyCx<'a>) -> TyResult<Value<'a>> {
        let b: &'a TyBuilder<'a> = cx.a.alloc(TyBuilder { head: v[0], tail: None, len: 1 });
        Ok(Value::new(cx.a, Some(b)))
    }

    pub(super) fn ty_m_cons<'a, const LI: usize, const EI: usize>(v: &[Value<'a>], _l: &[Loc], _loc: Loc, cx: TyCx<'a>) -> TyResult<Value<'a>> {
        let tail = ty_get::<Option<&'a TyBuilder<'a>>>(&v[LI]);
        let b: &'a TyBuilder<'a> = cx.a.alloc(TyBuilder { head: v[EI], tail, len: tail.map_or(0, |t| t.len) + 1 });
        Ok(Value::new(cx.a, Some(b)))
    }

    #[inline]
    pub(super) fn ty_m_none<'a, T: ArenaValue<'a>>(cx: TyCx<'a>) -> TyResult<Value<'a>> {
        Ok(Value::new(cx.a, None::<T>))
    }

    #[inline]
    pub(super) fn ty_m_some<'a, T: ArenaValue<'a>>(v: &[Value<'a>], cx: TyCx<'a>) -> TyResult<Value<'a>> {
        Ok(Value::new(cx.a, Some(ty_get::<T>(&v[0]))))
    }

    #[inline]
    pub(super) fn ty_m_empty<'a, T: ArenaValue<'a>>(cx: TyCx<'a>) -> TyResult<Value<'a>> {
        let l: &'a [T] = &[];
        Ok(Value::new(cx.a, l))
    }

    /// The list a builder holds, in order
    #[inline]
    pub(super) fn ty_m_freeze<'a, T: ArenaValue<'a>>(v: &[Value<'a>], cx: TyCx<'a>) -> TyResult<Value<'a>> {
        let b = ty_get::<Option<&'a TyBuilder<'a>>>(&v[0]);
        let n = b.map_or(0, |b| b.len);
        let l: &'a [T] = if n == 0 {
            &[]
        } else {
            // Fill from the back: the builder holds the last element first
            let p = cx.a.alloc_raw(size_of::<T>() * n, align_of::<T>()) as *mut T;
            let mut c = b;
            let mut i = n;
            while let Some(x) = c {
                i -= 1;
                unsafe { p.add(i).write(ty_get::<T>(&x.head)) };
                c = x.tail;
            }
            unsafe { std::slice::from_raw_parts(p, n) }
        };
        Ok(Value::new(cx.a, l))
    }
