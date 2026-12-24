// ---------------------------------------------------------------------------
// polypact arena runtime (Rust): the arena, values that own their arena, the values the parser
// keeps on its stack, and lists, strings and maps in the arena. Generated code; do not edit.
// ---------------------------------------------------------------------------

use std::any::TypeId as TyTypeId;
use std::cell::Cell as TyCell;
use std::marker::PhantomData as TyPhantomData;
use std::mem::{align_of, size_of, MaybeUninit as TyMaybeUninit};
use std::sync::Arc as TyArc;

/// A bump allocator. Everything a parse builds (and the text it was built from) lives in it
/// and is freed at once when it is dropped or `reset`. It may hold the results of several parses; nothing
/// in it needs `Drop` (only `Copy` values are stored).
pub struct Arena {
    ptr: TyCell<*mut u8>,
    end: TyCell<*mut u8>,
    /// Every chunk: start and size (all aligned to TY_ARENA_ALIGN); the current one is last
    chunks: std::cell::RefCell<Vec<(*mut u8, usize)>>,
    /// Bytes handed out, for `allocated_bytes`
    used: TyCell<usize>,
    /// The least size of the first chunk
    first: usize,
    /// The last lists made by `prepend`, which finds them by their start, and the one to
    /// forget next
    stacks: [TyCell<TyStack>; 8],
    next_stack: TyCell<usize>,
    /// Whether the arena was `reset`, so that it is used for several parses
    reused: bool,
    /// The memory for the values of `#[check]` functions, kept for the next parse if so
    scratch: TyCell<Option<Box<Arena>>>,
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
/// The first chunk of the copies that `to_owned` makes, which may be small
const TY_ARENA_FIRST_COPY: usize = 512;

impl Default for Arena {
    fn default() -> Self {
        Self::new()
    }
}

impl Arena {
    /// An empty arena (it allocates its first chunk when first used).
    pub fn new() -> Self {
        Self::starting_at(TY_ARENA_FIRST)
    }

    fn starting_at(first: usize) -> Self {
        Arena {
            ptr: TyCell::new(std::ptr::null_mut()),
            end: TyCell::new(std::ptr::null_mut()),
            chunks: Default::default(),
            used: TyCell::new(0),
            first,
            stacks: [const { TyCell::new(TY_NO_STACK) }; 8],
            next_stack: TyCell::new(0),
            reused: false,
            scratch: TyCell::new(None),
        }
    }

    /// Free everything allocated so far, keeping the largest chunk for the next parses. The
    /// borrow checker ensures that no value from the arena is still in use.
    pub fn reset(&mut self) {
        self.reused = true;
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
        let left = self.end.get() as usize - p as usize;
        let pad = (p as usize).wrapping_neg() & (align - 1);
        // (written so that no size overflows)
        if !p.is_null() && size <= left && pad <= left - size {
            let r = unsafe { p.add(pad) };
            self.ptr.set(unsafe { r.add(size) });
            self.used.set(self.used.get() + size);
            return r;
        }
        self.grow(size, align)
    }

    #[cold]
    fn grow(&self, size: usize, align: usize) -> *mut u8 {
        let last = self.chunks.borrow().last().map_or(self.first / 2, |c| c.1);
        // (`from_size_align` fails for a size over isize::MAX)
        let layout = size
            .checked_add(align)
            .map(|n| last.saturating_mul(2).max(n))
            .and_then(|n| n.checked_next_multiple_of(TY_ARENA_ALIGN))
            .and_then(|n| std::alloc::Layout::from_size_align(n, TY_ARENA_ALIGN).ok())
            .expect("polypact: arena chunk too large");
        let n = layout.size();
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

    /// Room for `n` values
    #[inline]
    fn alloc_uninit<T>(&self, n: usize) -> *mut T {
        let size = size_of::<T>().checked_mul(n).expect("polypact: slice too large");
        self.alloc_raw(size, align_of::<T>()) as *mut T
    }

    /// A slice of `n` values in the arena: `f(i)` for each index, in order.
    #[inline]
    pub fn alloc_slice_with<T: Copy>(&self, n: usize, mut f: impl FnMut(usize) -> T) -> &[T] {
        if n == 0 {
            return &[];
        }
        let p = self.alloc_uninit::<T>(n);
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
        // (n elements of at least one byte are in memory, so this sum does not overflow)
        let p = self.alloc_uninit::<T>(room + 1 + n);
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

/// The memory for the values that a `#[check]` function makes: an arena that is freed after the
/// check, or kept in the parse's arena when that one is reused.
struct TyScratch<'a> {
    main: &'a Arena,
    arena: Option<Box<Arena>>,
}

impl<'a> TyScratch<'a> {
    fn new(main: &'a Arena) -> Self {
        TyScratch { main, arena: Some(main.scratch.take().unwrap_or_default()) }
    }

    fn arena(&self) -> &Arena {
        self.arena.as_ref().unwrap()
    }
}

impl Drop for TyScratch<'_> {
    fn drop(&mut self) {
        if self.main.reused {
            let mut a = self.arena.take().unwrap();
            a.reset();
            self.main.scratch.set(Some(a));
        }
    }
}

/// A family of types that differ in the lifetime of the arena: `Self` is the type at `'static`
/// (`Expr<'static>`), and `At<'a>` is the same type at `'a`. Every type of the spec is one, and so
/// are the lists, options, tuples and maps of them. It names the type of an `Owned`.
///
/// # Safety
///
/// `At<'a>` must be `Self` with `'a` for `'static`: plain data without interior mutability that
/// refers only to the arena it is in and to `'static` data, and that gives no access to the
/// `Arena` itself. Only the generated code implements it.
pub unsafe trait Family: 'static {
    type At<'a>: Copy + 'a;
    /// `v` itself. (For the types of the spec the body is `v`, so the compiler checks that the
    /// lifetime may be shortened.)
    fn shorten<'s, 'l: 's>(v: Self::At<'l>) -> Self::At<'s>;
}

/// The values that can be kept in the arena and on the parser's stack (`StackValue`): every type of
/// the spec (they are all `Copy` and need no `Drop`). `Static` is the same type with `'static`
/// for `'a`; it identifies the type in `StackValue::get`.
///
/// # Safety
///
/// `Static` must be `Self` with `'static` for `'a`, and no other implementing type may have
/// the same `Static` (`StackValue::get` reads a value as any type with its `Static`).
pub unsafe trait ArenaValue<'a>: Copy + 'a {
    type Static: Family;
    /// A deep copy in another arena, strings included.
    fn copy_into<'b>(self, arena: &'b Arena) -> <Self::Static as Family>::At<'b>;
}

macro_rules! ty_arena_plain {
    ($($t:ty),*) => {
        $(unsafe impl Family for $t {
            type At<'a> = $t;
            fn shorten<'s, 'l: 's>(v: $t) -> $t {
                v
            }
        }
        unsafe impl<'a> ArenaValue<'a> for $t {
            type Static = $t;
            fn copy_into<'b>(self, _arena: &'b Arena) -> $t {
                self
            }
        })*
    };
}
ty_arena_plain!(i64, f64, bool, (), Loc);

unsafe impl Family for &'static str {
    type At<'a> = &'a str;
    fn shorten<'s, 'l: 's>(v: &'l str) -> &'s str {
        v
    }
}

unsafe impl<'a> ArenaValue<'a> for &'a str {
    type Static = &'static str;
    fn copy_into<'b>(self, arena: &'b Arena) -> &'b str {
        arena.alloc_str(self)
    }
}

unsafe impl<T: Family> Family for &'static [T] {
    type At<'a> = &'a [T::At<'a>];
    fn shorten<'s, 'l: 's>(v: &'l [T::At<'l>]) -> &'s [T::At<'s>] {
        // Safety: the two types differ in lifetimes only, and `T` shows that its own may be
        // shortened (the compiler does not see this through `At`).
        unsafe { std::mem::transmute::<&'l [T::At<'l>], &'s [T::At<'s>]>(v) }
    }
}

unsafe impl<'a, T: ArenaValue<'a>> ArenaValue<'a> for &'a [T] {
    type Static = &'static [T::Static];
    fn copy_into<'b>(self, arena: &'b Arena) -> &'b [<T::Static as Family>::At<'b>] {
        arena.alloc_slice_with(self.len(), |i| self[i].copy_into(arena))
    }
}

unsafe impl<T: Family> Family for Option<T> {
    type At<'a> = Option<T::At<'a>>;
    fn shorten<'s, 'l: 's>(v: Option<T::At<'l>>) -> Option<T::At<'s>> {
        v.map(T::shorten)
    }
}

unsafe impl<'a, T: ArenaValue<'a>> ArenaValue<'a> for Option<T> {
    type Static = Option<T::Static>;
    fn copy_into<'b>(self, arena: &'b Arena) -> Option<<T::Static as Family>::At<'b>> {
        self.map(|x| x.copy_into(arena))
    }
}

macro_rules! ty_arena_tuple {
    ($($t:ident $i:tt),+) => {
        unsafe impl<$($t: Family),+> Family for ($($t,)+) {
            type At<'a> = ($($t::At<'a>,)+);
            fn shorten<'s, 'l: 's>(v: Self::At<'l>) -> Self::At<'s> {
                ($($t::shorten(v.$i),)+)
            }
        }
        unsafe impl<'a, $($t: ArenaValue<'a>),+> ArenaValue<'a> for ($($t,)+) {
            type Static = ($($t::Static,)+);
            fn copy_into<'b>(self, arena: &'b Arena) -> <Self::Static as Family>::At<'b> {
                ($(self.$i.copy_into(arena),)+)
            }
        }
    };
}
ty_arena_tuple!(A 0);
ty_arena_tuple!(A 0, B 1);
ty_arena_tuple!(A 0, B 1, C 2);
ty_arena_tuple!(A 0, B 1, C 2, D 3);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
ty_arena_tuple!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);

// ---------------- Values that own their arena ----------------

/// The arena of an `Owned`.
struct TyShared(Arena);

// Safety: an `Owned` gives no access to its arena, so nothing uses its cells once the value is
// made; the threads share memory that does not change. (`Owned` is `Send` and `Sync` if its value
// is, which the compiler checks.)
unsafe impl Send for TyShared {}
unsafe impl Sync for TyShared {}

/// A value of the spec together with the arena it lives in, so that it has no lifetime:
/// `Owned<Program<'static>>`. `clone` shares the arena, which is freed with the last `Owned` of it.
/// It can be sent to and shared between threads.
///
/// `to_owned` copies a value out of an arena, and `new` or `try_new` make one without a copy:
/// `Owned::try_new(|arena| parse_program(arena, text).into_result())`.
pub struct Owned<T: Family> {
    // Not a plain `T::At<'static>`: a function that takes an `Owned` and drops it frees the arena
    // while the references inside its argument count as in use.
    value: TyMaybeUninit<T::At<'static>>,
    shared: TyArc<TyShared>,
}

impl<T: Family> Owned<T> {
    /// The value that `f` makes in a new arena.
    pub fn new(f: impl for<'a> FnOnce(&'a Arena) -> T::At<'a>) -> Self {
        match Self::try_new(|a| Ok::<_, std::convert::Infallible>(f(a))) {
            Ok(o) => o,
            Err(e) => match e {},
        }
    }

    /// The value that `f` makes in a new arena, or its error:
    /// `Owned::try_new(|arena| parse_program(arena, text).into_result())`.
    pub fn try_new<E>(f: impl for<'a> FnOnce(&'a Arena) -> Result<T::At<'a>, E>) -> Result<Self, E> {
        let shared = TyArc::new(TyShared(Arena::new()));
        let value = f(ty_shared_arena(&shared))?;
        Ok(Owned { value: TyMaybeUninit::new(value), shared })
    }

    /// The value, for as long as `self` is borrowed.
    pub fn get(&self) -> T::At<'_> {
        // Safety: `value` was initialized, and `shared` keeps what it refers to
        T::shorten(unsafe { self.value.assume_init() })
    }

    /// A part of the value, which shares the arena: `program.map::<Expr>(|p| p.main)`.
    pub fn map<U: Family>(&self, f: impl for<'a> FnOnce(Borrowed<'a, T>) -> U::At<'a>) -> Owned<U> {
        // Safety: as in `get`; the value may have the lifetime of the arena, as `f` does not know it
        // and the result shares the arena
        let value = f(Borrowed(unsafe { self.value.assume_init() }));
        Owned { value: TyMaybeUninit::new(value), shared: self.shared.clone() }
    }

    /// All that a parse gives which `f` runs in a new arena:
    /// `Owned::new_parsed(|arena| parse_program(arena, text))`. The value and the diagnostics
    /// share the arena.
    pub fn new_parsed(f: impl for<'a> FnOnce(&'a Arena) -> Parsed<T::At<'a>, TyDiag<'a>>) -> Parsed<Owned<T>, Owned<TyDiag<'static>>> {
        let shared = TyArc::new(TyShared(Arena::new()));
        let r = f(ty_shared_arena(&shared));
        let diagnostics = r.diagnostics.into_iter().map(|d| d.ty_map(|v| Some(Owned { value: TyMaybeUninit::new(v), shared: shared.clone() })));
        let diagnostics = diagnostics.collect();
        //@if kept
        Parsed { value: r.value.map(|v| Owned { value: TyMaybeUninit::new(v), shared }), errors: r.errors, diagnostics, skipped: r.skipped }
        //@else
        //@- Parsed { value: r.value.map(|v| Owned { value: TyMaybeUninit::new(v), shared }), errors: r.errors, diagnostics }
        //@end
    }
}

impl TyInfo for Owned<TyDiag<'static>> {
    fn ty_info(&self) -> Option<DiagnosticInfo> {
        self.get().ty_info()
    }
}

/// The arena of an `Owned` that is being made
fn ty_shared_arena(s: &TyArc<TyShared>) -> &'static Arena {
    // Safety: the arena does not move (it is in the `TyArc`). The functions that get it work for any
    // lifetime, so they cannot keep it, and their results stay with a clone of the `TyArc`.
    unsafe { &*(&s.0 as *const Arena) }
}

/// The value given to the function of `Owned::map` (`*p`; its fields are `p.main`).
pub struct Borrowed<'a, T: Family>(T::At<'a>);

impl<'a, T: Family> std::ops::Deref for Borrowed<'a, T> {
    type Target = T::At<'a>;
    fn deref(&self) -> &T::At<'a> {
        &self.0
    }
}

impl<T: Family> Clone for Owned<T> {
    fn clone(&self) -> Self {
        Owned { value: self.value, shared: self.shared.clone() }
    }
}

impl<T: Family> fmt::Debug for Owned<T>
where
    for<'a> T::At<'a>: fmt::Debug,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.get().fmt(f)
    }
}

impl<T: Family> PartialEq for Owned<T>
where
    for<'a> T::At<'a>: PartialEq,
{
    fn eq(&self, other: &Self) -> bool {
        // (both at one lifetime)
        fn eq<'s, T: Family>(a: T::At<'s>, b: T::At<'s>) -> bool
        where
            T::At<'s>: PartialEq,
        {
            a == b
        }
        eq::<T>(self.get(), other.get())
    }
}

impl<T: Family> ToSexp for Owned<T>
where
    for<'a> T::At<'a>: ToSexp,
{
    fn sexp(&self) -> String {
        self.get().sexp()
    }
    fn sexp_top(&self) -> String {
        self.get().sexp_top()
    }
}

/// A deep copy of a value, strings included, in an arena of its own: `to_owned(program.main)`.
pub fn to_owned<'a, V: ArenaValue<'a>>(v: V) -> Owned<V::Static> {
    let shared = TyArc::new(TyShared(Arena::starting_at(TY_ARENA_FIRST_COPY)));
    let value = v.copy_into(ty_shared_arena(&shared));
    Owned { value: TyMaybeUninit::new(value), shared }
}

// ---------------- Values on the parser's stack ----------------

fn ty_type_id<T: 'static>() -> TyTypeId {
    TyTypeId::of::<T>()
}

/// A value on the parser's stack (`StackElement::value`, `Checkpoint::Accepted`): a value of any
/// arena type, kept inline when it fits in two words and in the arena otherwise. `get` reads
/// it back as the type it was made with.
#[derive(Clone, Copy)]
pub struct StackValue<'a> {
    w: TyMaybeUninit<[usize; 2]>,
    id: fn() -> TyTypeId,
    _p: TyPhantomData<&'a ()>,
}

impl<'a> StackValue<'a> {
    #[inline(always)]
    fn inline<T>() -> bool {
        size_of::<T>() <= size_of::<[usize; 2]>() && align_of::<T>() <= align_of::<usize>()
    }

    /// `v` as a value on the stack (in `a` if it does not fit inline).
    #[inline]
    pub fn new<T: ArenaValue<'a>>(a: &'a Arena, v: T) -> Self {
        let mut w = TyMaybeUninit::<[usize; 2]>::uninit();
        unsafe {
            if Self::inline::<T>() {
                (w.as_mut_ptr() as *mut T).write(v);
            } else {
                (w.as_mut_ptr() as *mut *const T).write(a.alloc(v) as *const T);
            }
        }
        StackValue { w, id: ty_type_id::<T::Static>, _p: TyPhantomData }
    }

    /// The unit value `()`.
    pub fn unit() -> Self {
        StackValue { w: TyMaybeUninit::uninit(), id: ty_type_id::<()>, _p: TyPhantomData }
    }

    /// Whether the value has type `T`.
    pub fn is<T: ArenaValue<'a>>(&self) -> bool {
        (self.id)() == TyTypeId::of::<T::Static>()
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

impl fmt::Debug for StackValue<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StackValue(..)")
    }
}

/// The value of a stack entry. The generated actions read their right-hand sides with the
/// types the grammar gives them, so the type is right (checked with debug assertions).
#[inline(always)]
fn ty_get<'a, T: ArenaValue<'a>>(v: &StackValue<'a>) -> T {
    debug_assert!(v.is::<T>(), "polypact: unexpected value type on the stack: expected {}", std::any::type_name::<T>());
    unsafe { v.get_unchecked() }
}

/// The value of the spec type `SyntaxError` (the value of the `error` symbol and of ERROR tokens):
/// a `SyntaxError` in the arena.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorValue<'a> {
    pub loc: Loc,
    pub message: &'a str,
    pub expected: &'a [&'a str],
    pub found: &'a str,
    // #if locale
    /// As in `SyntaxError`
    #[doc(hidden)]
    pub source: &'a str,
    // #end
}

unsafe impl Family for ErrorValue<'static> {
    type At<'a> = ErrorValue<'a>;
    fn shorten<'s, 'l: 's>(v: ErrorValue<'l>) -> ErrorValue<'s> {
        v
    }
}

unsafe impl<'a> ArenaValue<'a> for ErrorValue<'a> {
    type Static = ErrorValue<'static>;
    fn copy_into<'b>(self, arena: &'b Arena) -> ErrorValue<'b> {
        ErrorValue {
            loc: self.loc,
            message: self.message.copy_into(arena),
            expected: self.expected.copy_into(arena),
            found: self.found.copy_into(arena),
            // #if locale
            source: self.source.copy_into(arena),
            // #end
        }
    }
}

impl<'a> ErrorValue<'a> {
    /// A copy of an error in the arena.
    pub fn new(a: &'a Arena, e: &SyntaxError) -> Self {
        ErrorValue {
            loc: e.loc,
            message: a.alloc_str(&e.message),
            expected: a.alloc_slice_with(e.expected.len(), |i| a.alloc_str(&e.expected[i])),
            found: a.alloc_str(&e.found),
            // #if locale
            source: a.alloc_str(&e.source),
            // #end
        }
    }

    /// The error as an owned `SyntaxError`.
    pub fn to_error(&self) -> SyntaxError {
        SyntaxError {
            loc: self.loc,
            message: self.message.to_string(),
            expected: self.expected.iter().map(|x| x.to_string()).collect(),
            found: self.found.to_string(),
            // #if locale
            source: self.source.to_string(),
            // #end
        }
    }
}

impl fmt::Display for ErrorValue<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.loc.start, self.message)
    }
}

impl ToSexp for ErrorValue<'_> {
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

// ---------------- Reports of checks ----------------

/// The collector of the reports of a `#[check]` function, passed to the functions that report.
/// The function runs in a scratch arena: `add` copies what a report keeps into the parse's.
struct TyReporter<'r, 'a> {
    /// The level that the diagnostic with this index in `DIAGNOSTICS` is set to, if any
    level_of: &'r dyn Fn(usize) -> Option<Level>,
    a: &'a Arena,
    out: std::cell::RefCell<Vec<Report<TyDiag<'a>>>>,
}

impl<'r, 'a> TyReporter<'r, 'a> {
    fn new(a: &'a Arena, level_of: &'r dyn Fn(usize) -> Option<Level>) -> Self {
        TyReporter { level_of, a, out: Default::default() }
    }

    /// The level of a report at `level` of the diagnostic with this index (`None`: dropped).
    fn level(&self, level: Level, diagnostic: Option<usize>) -> Level {
        diagnostic.and_then(|d| (self.level_of)(d)).unwrap_or(level)
    }

    /// Record a report at the level `level()` gave (the message is built only then).
    fn add(&self, level: Level, diagnostic: Option<TyDiag<'_>>, message: &str, loc: Loc) {
        let diagnostic = diagnostic.map(|d| d.copy_into(self.a));
        self.out.borrow_mut().push(ty_report(level, diagnostic, ty_fail(message, loc)));
    }

    /// The reports, in the order they were made; an error raised in the check function (`r`)
    /// is the last, at level `Error`.
    fn finish(self, r: TyResult<()>) -> Vec<Report<TyDiag<'a>>> {
        let mut out = self.out.into_inner();
        if let Err(e) = r {
            out.push(ty_report(Level::Error, None, e));
        }
        out
    }
}

//@fx
// ---------------- The states of the handlers ----------------

/// The current state of a handler, which operations read and change. It has a value before any action or
/// guard runs: the parser sets it.
struct TyState<T>(TyCell<TyMaybeUninit<T>>);

impl<T: Copy> TyState<T> {
    #[inline]
    fn get(&self) -> T {
        unsafe { self.0.get().assume_init() }
    }

    #[inline]
    fn set(&self, v: T) {
        self.0.set(TyMaybeUninit::new(v));
    }
}

//@end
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
    fn copy_into<'b>(self, arena: &'b Arena) -> <Self::Static as Family>::At<'b> {
        Map { root: ty_map_copy(self.root, arena) }
    }
}

unsafe impl<K: Family, V: Family> Family for Map<'static, K, V> {
    type At<'a> = Map<'a, K::At<'a>, V::At<'a>>;
    fn shorten<'s, 'l: 's>(v: Self::At<'l>) -> Self::At<'s> {
        // Safety: as for slices
        unsafe { std::mem::transmute_copy::<Self::At<'l>, Self::At<'s>>(&v) }
    }
}

/// A copy of the nodes under `n` (the copies of the keys have the same order)
fn ty_map_copy<'a, 'b, K: ArenaValue<'a>, V: ArenaValue<'a>>(
    n: TyMapLink<'a, K, V>,
    arena: &'b Arena,
) -> TyMapLink<'b, <K::Static as Family>::At<'b>, <V::Static as Family>::At<'b>> {
    let n = n?;
    let (left, right) = (ty_map_copy(n.left, arena), ty_map_copy(n.right, arena));
    Some(arena.alloc(TyMapNode { k: n.k.copy_into(arena), v: n.v.copy_into(arena), height: n.height, size: n.size, left, right }))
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

impl<'a, K: Copy + Ord + ToSexp + 'a, V: Copy + ToSexp + 'a> ToSexp for Map<'a, K, V> {
    fn sexp(&self) -> String {
        let mut s = String::from("(Map");
        for (k, v) in self.entries() {
            s.push_str(&format!(" ({} {})", k.sexp(), v.sexp()));
        }
        s.push(')');
        s
    }
}

// ---------------- Lists and strings in actions ----------------

#[inline]
fn ty_cons<'a, T: Copy>(a: &'a Arena, h: T, t: &[T]) -> &'a [T] {
    a.prepend(h, t)
}

fn ty_append<'a, T: Copy>(a: &'a Arena, x: &'a [T], y: &'a [T]) -> &'a [T] {
    if x.is_empty() {
        return y;
    }
    if y.is_empty() {
        return x;
    }
    a.alloc_slice_with(x.len() + y.len(), |i| if i < x.len() { x[i] } else { y[i - x.len()] })
}

fn ty_rev<'a, T: Copy>(a: &'a Arena, x: &[T]) -> &'a [T] {
    a.alloc_slice_with(x.len(), |i| x[x.len() - 1 - i])
}

/// The strings joined (one of them as is if the others are empty)
fn ty_concat<'a>(a: &'a Arena, parts: &[&'a str]) -> &'a str {
    let mut nonempty = parts.iter().filter(|s| !s.is_empty());
    match (nonempty.next(), nonempty.next()) {
        (None, _) => "",
        (Some(s), None) => s,
        _ => {
            let n = parts.iter().try_fold(0usize, |n, s| n.checked_add(s.len())).expect("polypact: string too large");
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

fn ty_int_str(a: &Arena, n: i64) -> &str {
    a.alloc_str(&n.to_string())
}

/// The characters of s, each a slice of it
fn ty_chars<'a>(a: &'a Arena, s: &'a str) -> &'a [&'a str] {
    let mut it = s.char_indices();
    a.alloc_slice_with(s.chars().count(), |_| {
        let (i, c) = it.next().unwrap();
        &s[i..i + c.len_utf8()]
    })
}

fn ty_char_code(s: &str) -> i64 {
    s.chars().next().map_or(-1, |c| c as i64)
}

// #if locale
fn ty_quote_in<'a>(a: &'a Arena, s: &'a str) -> &'a str {
    if s.bytes().any(|b| (1..=4).contains(&b)) { a.alloc_str(&ty_quote(s)) } else { s }
}
// #end

fn ty_char_of(a: &Arena, n: i64) -> &str {
    let c = u32::try_from(n).ok().and_then(char::from_u32).unwrap_or('\u{FFFD}');
    a.alloc_str(c.encode_utf8(&mut [0; 4]))
}

// ---------------- Actions for EBNF expansions ----------------

/// A list under construction: a reversed linked list in the arena
#[derive(Clone, Copy)]
struct TyBuilder<'a> {
    head: StackValue<'a>,
    tail: Option<&'a TyBuilder<'a>>,
    len: usize,
}

unsafe impl<'a> ArenaValue<'a> for &'a TyBuilder<'a> {
    type Static = &'static TyBuilder<'static>;
    fn copy_into<'b>(self, _arena: &'b Arena) -> &'b TyBuilder<'b> {
        unreachable!("a list under construction is never a result")
    }
}

unsafe impl Family for &'static TyBuilder<'static> {
    type At<'a> = &'a TyBuilder<'a>;
    fn shorten<'s, 'l: 's>(v: &'l TyBuilder<'l>) -> &'s TyBuilder<'s> {
        v
    }
}

fn ty_m_unit<'a>(_v: &[StackValue<'a>], _l: &[Loc], _loc: Loc, _cx: TyCx<'a>) -> TyResult<StackValue<'a>> {
    Ok(StackValue::unit())
}

/// The value of a symbol, as it is
fn ty_m_pick<'a, const I: usize>(v: &[StackValue<'a>], _l: &[Loc], _loc: Loc, _cx: TyCx<'a>) -> TyResult<StackValue<'a>> {
    Ok(v[I])
}

fn ty_m_nil<'a>(_v: &[StackValue<'a>], _l: &[Loc], _loc: Loc, cx: TyCx<'a>) -> TyResult<StackValue<'a>> {
    Ok(StackValue::new(cx.a, None::<&'a TyBuilder<'a>>))
}

fn ty_m_single<'a>(v: &[StackValue<'a>], _l: &[Loc], _loc: Loc, cx: TyCx<'a>) -> TyResult<StackValue<'a>> {
    let b: &'a TyBuilder<'a> = cx.a.alloc(TyBuilder { head: v[0], tail: None, len: 1 });
    Ok(StackValue::new(cx.a, Some(b)))
}

fn ty_m_cons<'a, const LI: usize, const EI: usize>(v: &[StackValue<'a>], _l: &[Loc], _loc: Loc, cx: TyCx<'a>) -> TyResult<StackValue<'a>> {
    let tail = ty_get::<Option<&'a TyBuilder<'a>>>(&v[LI]);
    let b: &'a TyBuilder<'a> = cx.a.alloc(TyBuilder { head: v[EI], tail, len: tail.map_or(0, |t| t.len) + 1 });
    Ok(StackValue::new(cx.a, Some(b)))
}

/// The list a builder holds, in order
#[inline]
fn ty_m_freeze<'a, T: ArenaValue<'a>>(v: &[StackValue<'a>], cx: TyCx<'a>) -> TyResult<StackValue<'a>> {
    let b = ty_get::<Option<&'a TyBuilder<'a>>>(&v[0]);
    let n = b.map_or(0, |b| b.len);
    let l: &'a [T] = if n == 0 {
        &[]
    } else {
        // Fill from the back: the builder holds the last element first
        let p = cx.a.alloc_uninit::<T>(n);
        let mut c = b;
        let mut i = n;
        while let Some(x) = c {
            i -= 1;
            unsafe { p.add(i).write(ty_get::<T>(&x.head)) };
            c = x.tail;
        }
        unsafe { std::slice::from_raw_parts(p, n) }
    };
    Ok(StackValue::new(cx.a, l))
}
