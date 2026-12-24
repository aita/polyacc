// ---------------------------------------------------------------------------
// polypact runtime (C++17), public part. Generated code; do not edit.
// ---------------------------------------------------------------------------

/// A source position. `offset` is a UTF-8 byte offset; `line` / `col` are 1-based (`col` counts characters).
struct Pos {
    size_t offset = 0;
    size_t line = 1;
    size_t col = 1;
};

inline bool operator==(const Pos& a, const Pos& b) { return a.offset == b.offset && a.line == b.line && a.col == b.col; }
inline bool operator!=(const Pos& a, const Pos& b) { return !(a == b); }

/// `line:col`
inline std::string to_string(const Pos& p) { return std::to_string(p.line) + ":" + std::to_string(p.col); }
inline std::ostream& operator<<(std::ostream& o, const Pos& p) { return o << to_string(p); }

/// Half-open range [start, end).
struct Loc {
    Pos start;
    Pos end;
};

inline bool operator==(const Loc& a, const Loc& b) { return a.start == b.start && a.end == b.end; }
inline bool operator!=(const Loc& a, const Loc& b) { return !(a == b); }

/// `line:col-line:col`
inline std::string to_string(const Loc& l) { return to_string(l.start) + "-" + to_string(l.end); }
inline std::ostream& operator<<(std::ostream& o, const Loc& l) { return o << to_string(l); }

inline constexpr Pos START_POS{0, 1, 1};
/// The empty location at the start of the input.
inline constexpr Loc NO_LOC{START_POS, START_POS};

/// The value of type `()`.
using Unit = std::monostate;

// Under AddressSanitizer, the memory an arena keeps at `reset()` is poisoned until it is
// allocated again, so reading a value after a reset is reported like a use after free.
#ifndef TY_ASAN
#if defined(__SANITIZE_ADDRESS__)
#define TY_ASAN 1
#elif defined(__has_feature)
#if __has_feature(address_sanitizer)
#define TY_ASAN 1
#endif
#endif
#endif
#ifdef TY_ASAN
extern "C" void __asan_poison_memory_region(void const volatile* addr, size_t size);
extern "C" void __asan_unpoison_memory_region(void const volatile* addr, size_t size);
#endif

template <class TyK, class TyV>
class Map;

/// The memory that parse results live in: a bump allocator. The parse functions take an `Arena&`
/// and return values that point into it (strings are `std::string_view`s of it, lists slices of
/// it, nodes pointers to it); they stay valid until the arena is `reset()` or destroyed, and no
/// longer. One arena may hold several parses. Moving an arena keeps its values valid (the memory
/// does not move); it cannot be copied. `to_owned` copies a value out for keeping it longer.
class Arena {
public:
    Arena() = default;
    Arena(const Arena&) = delete;
    Arena& operator=(const Arena&) = delete;
    Arena(Arena&& o) noexcept { take(o); }
    Arena& operator=(Arena&& o) noexcept {
        if (this != &o) {
            release(false);
            take(o);
        }
        return *this;
    }
    ~Arena() { release(false); }

    /// Uninitialized memory for `size` bytes aligned to `align` (a power of 2).
    void* alloc(size_t size, size_t align) {
        uintptr_t p = (reinterpret_cast<uintptr_t>(cur_) + (align - 1)) & ~static_cast<uintptr_t>(align - 1);
        if (!cur_ || size > static_cast<size_t>(reinterpret_cast<uintptr_t>(end_) - p) || p > reinterpret_cast<uintptr_t>(end_))
            return grow(size, align);
        cur_ = reinterpret_cast<char*>(p + size);
#ifdef TY_ASAN
        __asan_unpoison_memory_region(reinterpret_cast<void*>(p), size);
#endif
        return reinterpret_cast<void*>(p);
    }
    /// Uninitialized memory for `n` values of type T.
    template <class T>
    T* alloc_n(size_t n) {
        if (n > SIZE_MAX / sizeof(T)) std::abort();
        return static_cast<T*>(alloc(sizeof(T) * n, alignof(T)));
    }
    /// A new `T{args...}` in the arena. Its destructor, if it has one, runs at `reset()` or
    /// destruction.
    template <class T, class... A>
    T* make(A&&... args) {
        T* t = new (alloc(sizeof(T), alignof(T))) T{std::forward<A>(args)...};
        if constexpr (!std::is_trivially_destructible_v<T>) {
            Fin* f = new (alloc(sizeof(Fin), alignof(Fin))) Fin{[](void* q) { static_cast<T*>(q)->~T(); }, t, fins_};
            fins_ = f;
        }
        return t;
    }
    /// A copy of the string in the arena.
    std::string_view str(std::string_view s) {
        if (s.empty()) return std::string_view();
        char* p = static_cast<char*>(alloc(s.size(), 1));
        std::memcpy(p, s.data(), s.size());
        return std::string_view(p, s.size());
    }
    /// Where to build the list of a new element and the `n` elements at `rest` (of `size` bytes
    /// each): right before `rest`, and then only the new element is still to be written, or in new
    /// memory for all `n + 1`. A list may be used as a stack, which grows at its front. So when `rest`
    /// is the newest list in memory that this function gave out, and there is room in front of it,
    /// the element goes there. New memory has room for twice as many elements as were prepended in a
    /// row before (none for the first), so that other lists carry none, and at most for `n`, so that
    /// a stack takes amortized constant time. Lists of fewer than 8 elements always get new memory.
    /// Every element is written once: older lists never change.
    void* prepend(const void* rest, size_t n, size_t size, size_t align) {
        size_t room = 0, run = 1;
        Stack* s = nullptr;
        if (n >= 8) {
            for (Stack& e : stacks_)
                if (e.low == rest) s = &e;
            if (s && s->room > 0) {
                s->room--;
                s->run++;
                s->low -= size;
#ifdef TY_ASAN
                __asan_unpoison_memory_region(s->low, size);
#endif
                return s->low;
            }
            if (s) {
                room = s->run < n / 2 ? 2 * s->run : n;
                run = s->run + 1;
            } else {
                s = &stacks_[next_stack_++ % (sizeof(stacks_) / sizeof(stacks_[0]))];
            }
        }
        if (n >= SIZE_MAX / size - room) std::abort();
        char* p = static_cast<char*>(alloc((room + 1 + n) * size, align));
#ifdef TY_ASAN
        __asan_poison_memory_region(p, room * size);
#endif
        p += room * size;
        if (s) *s = Stack{p, room, run};
        return p;
    }
    /// Drop everything allocated (running the destructors registered by `make`), keeping the
    /// largest block of memory for reuse.
    void reset() {
        reused_ = true;
        release(true);
    }
    /// Whether `p` points into the arena's memory.
    bool contains(const void* p) const {
        uintptr_t q = reinterpret_cast<uintptr_t>(p);
        for (Block* b = blocks_; b; b = b->next)
            if (q > reinterpret_cast<uintptr_t>(b) && q - reinterpret_cast<uintptr_t>(b) < b->size) return true;
        return false;
    }
    /// Bytes reserved from the system (for the values of the arena).
    size_t capacity() const {
        size_t n = 0;
        for (Block* b = blocks_; b; b = b->next) n += b->size;
        return n;
    }

private:
    friend class TyScratch;
    template <class TyK, class TyV>
    friend class Map;
    struct Block {
        Block* next;
        size_t size;
    };
    struct Fin {
        void (*f)(void*);
        void* p;
        Fin* next;
    };
    /// A list made by `prepend`: where it starts, for how many elements there is room in front of
    /// it, and how many were prepended in a row to make it
    struct Stack {
        char* low;
        size_t room;
        size_t run;
    };
    Block* blocks_ = nullptr;
    char* cur_ = nullptr;
    char* end_ = nullptr;
    Fin* fins_ = nullptr;
    size_t next_size_ = 64 * 1024;
    Stack stacks_[8] = {};  // the last ones, for `prepend` to find a list by its start
    size_t next_stack_ = 0;
    bool reused_ = false;             // whether it was reset, so that it is used for several parses
    std::unique_ptr<Arena> scratch_;  // the memory for `TyScratch`, kept for the next parse if so
    /// In a scratch arena: the maps of other arenas whose table was moved to a version in this one.
    /// It goes back to `node` before this arena is gone.
    struct Lent {
        void (*back)(void* node, const Arena* before);
        void* node;
        const Arena* before;
        Lent* next;
    };
    bool is_scratch_ = false;
    Lent* lent_ = nullptr;

    void take(Arena& o) {
        blocks_ = o.blocks_;
        cur_ = o.cur_;
        end_ = o.end_;
        fins_ = o.fins_;
        next_size_ = o.next_size_;
        for (size_t i = 0; i < sizeof(stacks_) / sizeof(stacks_[0]); i++) {
            stacks_[i] = o.stacks_[i];
            o.stacks_[i] = Stack{};
        }
        o.blocks_ = nullptr;
        o.cur_ = o.end_ = nullptr;
        o.fins_ = nullptr;
        reused_ = o.reused_;
        scratch_ = std::move(o.scratch_);
    }
    void* grow(size_t size, size_t align) {
        if (size > SIZE_MAX - align - sizeof(Block)) std::abort();
        size_t need = size + align + sizeof(Block);
        size_t bs = next_size_ > need ? next_size_ : need;
        if (next_size_ < (size_t)64 << 20) next_size_ *= 2;
        Block* b = static_cast<Block*>(std::malloc(bs));
        if (!b) std::abort();
        b->next = blocks_;
        b->size = bs;
        blocks_ = b;
        cur_ = reinterpret_cast<char*>(b + 1);
        end_ = reinterpret_cast<char*>(b) + bs;
        return alloc(size, align);
    }
    void release(bool keep) {
        for (Fin* f = fins_; f; f = f->next) f->f(f->p);
        fins_ = nullptr;
        for (Stack& s : stacks_) s = Stack{};
        Block* largest = nullptr;
        for (Block* b = blocks_; b;) {
            Block* n = b->next;
            if (keep && (!largest || b->size > largest->size)) {
                if (largest) std::free(largest);
                largest = b;
            } else {
                std::free(b);
            }
            b = n;
        }
        blocks_ = largest;
        if (largest) {
            largest->next = nullptr;
            cur_ = reinterpret_cast<char*>(largest + 1);
            end_ = reinterpret_cast<char*>(largest) + largest->size;
#ifdef TY_ASAN
            __asan_poison_memory_region(cur_, (size_t)(end_ - cur_));
#endif
        } else {
            cur_ = end_ = nullptr;
        }
    }
};

/// Internal: the memory for the values that a `#[check]` function makes: an arena that is freed after
/// the check, or kept in the parse's arena when that one is reused.
class TyScratch {
public:
    explicit TyScratch(Arena& main) : main_(main), a_(main.scratch_ ? std::move(main.scratch_) : std::make_unique<Arena>()) {
        a_->is_scratch_ = true;
    }
    TyScratch(const TyScratch&) = delete;
    TyScratch& operator=(const TyScratch&) = delete;
    ~TyScratch() {
        for (Arena::Lent* l = a_->lent_; l; l = l->next) l->back(l->node, l->before);
        a_->lent_ = nullptr;
        if (!main_.reused_) return;
        a_->reset();
        main_.scratch_ = std::move(a_);
    }
    Arena& arena() { return *a_; }

private:
    Arena& main_;
    std::unique_ptr<Arena> a_;
};

/// An immutable list (Pact's `List<T>`): a slice of an array in an arena, so copies, tails
/// (`[x, ..rest]`) and sharing are O(1). `List<T>::of(arena, {a, b})` makes one.
template <class T>
class List {
public:
    using value_type = T;
    using const_iterator = const T*;
    using iterator = const T*;

    List() = default;
    List(const T* items, size_t n) : p_(n ? items : nullptr), n_(n) {}
    /// A list of the items, copied into the arena.
    static List of(Arena& a, std::initializer_list<T> items) { return of(a, items.begin(), items.size()); }
    static List of(Arena& a, const T* items, size_t n) {
        if (n == 0) return List();
        T* p = a.alloc_n<T>(n);
        for (size_t i = 0; i < n; i++) new (p + i) T(items[i]);
        return List(p, n);
    }

    size_t size() const { return n_; }
    bool empty() const { return n_ == 0; }
    const T& operator[](size_t i) const { return p_[i]; }
    const T& front() const { return p_[0]; }
    const T& back() const { return p_[n_ - 1]; }
    const T* begin() const { return p_; }
    const T* end() const { return p_ + n_; }
    /// The list without its first `k` elements (O(1), shares the elements).
    List tail(size_t k = 1) const { return List(p_ + k, n_ - k); }
    std::vector<T> to_vector() const { return std::vector<T>(begin(), end()); }

private:
    const T* p_ = nullptr;
    size_t n_ = 0;
};

template <class T>
bool operator==(const List<T>& a, const List<T>& b) {
    if (a.size() != b.size()) return false;
    for (size_t i = 0; i < a.size(); i++)
        if (!(a[i] == b[i])) return false;
    return true;
}

template <class T>
bool operator!=(const List<T>& a, const List<T>& b) { return !(a == b); }

/// Internal: the hash function of maps, with a secret of the process, so that nobody can choose keys
/// that collide.
uint64_t ty_hash(const void* data, size_t n);
struct TyHash {
    size_t operator()(std::string_view s) const { return static_cast<size_t>(ty_hash(s.data(), s.size())); }
    template <class T, class = std::enable_if_t<std::is_integral_v<T> || std::is_enum_v<T>>>
    size_t operator()(T k) const {
        int64_t i = static_cast<int64_t>(k);
        return static_cast<size_t>(ty_hash(&i, sizeof i));
    }
};

/// A persistent map (`Map<K, V>`, DESIGN §3.5) in an arena: `set` and `remove` return a new map
/// and leave this one as it was. Keys are int64_t, std::string_view, bool or an enum class. All
/// versions share one hash table, held by the newest version used; every other version holds one
/// change and a pointer toward the holder ("rerooting", as for persistent arrays), so using only
/// the newest version costs one hash table operation, and using an older one first moves the
/// table back to it. A `Map` is a pointer: copies are free. Reading a map may move the table, so two
/// threads must not use versions of one map at the same time, not even to read them.
template <class TyK, class TyV>
class Map {
public:
    /// The empty map.
    Map() = default;

    /// The value of k, if any.
    std::optional<TyV> get(const TyK& k) const {
        if (!node_) return std::nullopt;
        reroot(node_);
        auto it = node_->table->find(k);
        if (it == node_->table->end()) return std::nullopt;
        return it->second;
    }
    /// This map with k bound to v (the new version lives in a).
    Map set(Arena& a, const TyK& k, const TyV& v) const { return change(a, k, std::optional<TyV>(v)); }
    /// This map without k.
    Map remove(Arena& a, const TyK& k) const { return change(a, k, std::nullopt); }
    bool contains(const TyK& k) const { return get(k).has_value(); }
    size_t size() const {
        if (!node_) return 0;
        reroot(node_);
        return node_->table->size();
    }
    bool empty() const { return size() == 0; }
    /// The bindings in key order (integers by value, strings by bytes, false before true, enum
    /// constructors in declaration order).
    std::vector<std::pair<TyK, TyV>> entries() const {
        std::vector<std::pair<TyK, TyV>> r;
        if (!node_) return r;
        reroot(node_);
        r.assign(node_->table->begin(), node_->table->end());
        std::sort(r.begin(), r.end(), [](const std::pair<TyK, TyV>& a, const std::pair<TyK, TyV>& b) { return a.first < b.first; });
        return r;
    }
    /// Internal: see `ty_in`.
    bool ty_in_arena(const Arena& a) const { return !node_ || a.contains(node_); }

private:
    struct Table : std::unordered_map<TyK, TyV, TyHash> {
        const Arena* lent = nullptr;  // the scratch arena that has versions of the map, if any
    };
    struct Node {
        // The holder has the table; any other version has a change (key and the value it has
        // in this version) and the next version toward the holder
        Table* table;
        TyK key;
        std::optional<TyV> val;
        Node* next;
    };
    Node* node_ = nullptr;

    /// Move the table to n, undoing the changes on the way and reversing the pointers.
    static void reroot(Node* n) {
        if (n->table) return;
        std::vector<Node*> path;
        for (Node* p = n; !p->table; p = p->next) path.push_back(p);
        for (size_t i = path.size(); i-- > 0;) {
            Node* p = path[i];
            Node* h = p->next;
            Table* t = h->table;
            std::optional<TyV> old;
            auto it = t->find(p->key);
            if (it != t->end()) {
                old = it->second;
                if (p->val) it->second = *p->val;
                else t->erase(it);
            } else if (p->val) {
                t->emplace(p->key, *p->val);
            }
            h->table = nullptr;
            h->key = p->key;
            h->val = old;
            h->next = p;
            p->table = t;
            p->val.reset();
            p->next = nullptr;
        }
    }

    static void give_back(void* node, const Arena* before) {
        Node* n = static_cast<Node*>(node);
        reroot(n);
        n->table->lent = before;
    }

    Map change(Arena& a, const TyK& k, std::optional<TyV> v) const {
        Map r;
        if (!node_) {
            Table* t = a.make<Table>();
            if (v) t->emplace(k, *v);
            r.node_ = a.make<Node>(t, TyK{}, std::optional<TyV>(), nullptr);
            return r;
        }
        reroot(node_);
        Table* t = node_->table;
        if (a.is_scratch_ && t->lent != &a && !a.contains(t)) {
            a.lent_ = a.make<Arena::Lent>(give_back, node_, t->lent, a.lent_);
            t->lent = &a;
        }
        std::optional<TyV> old;
        // Undoing a removal puts the key back: the one of the table, which may live longer than k
        TyK key = k;
        auto it = t->find(k);
        if (it != t->end()) {
            old = it->second;
            key = it->first;
            if (v) it->second = *v;
            else t->erase(it);
        } else if (v) {
            t->emplace(k, *v);
        }
        r.node_ = a.make<Node>(t, TyK{}, std::optional<TyV>(), nullptr);
        node_->table = nullptr;
        node_->key = key;
        node_->val = old;
        node_->next = r.node_;
        return r;
    }
};

// #if locale
/// Internal: a message in a language of `LOCALES`, from its template and arguments
std::string ty_message_in(std::string_view source, std::string_view locale);

// #end
/// One lexical, syntax, or semantic-action error. It owns its strings, so it outlives the arena of
/// the parse. `found` is the display name of the offending token ("" for action errors).
struct SyntaxError {
    Loc loc;
    std::string message;
    std::vector<std::string> expected;
    std::string found;
    // #if locale
    /// Internal: the message for `message_in`, its template and arguments
    std::string ty_source = {};
    // #end

    /// `line:col: message`
    std::string to_string() const { return ::POLYPACT_NS::to_string(loc.start) + ": " + message; }
    // #if locale
    /// The message in a language of `LOCALES`. What that does not translate stays English.
    std::string message_in(std::string_view locale) const;
    // #end
};

inline bool operator==(const SyntaxError& a, const SyntaxError& b) {
    return a.loc == b.loc && a.message == b.message && a.expected == b.expected && a.found == b.found;
}
inline bool operator!=(const SyntaxError& a, const SyntaxError& b) { return !(a == b); }
inline std::ostream& operator<<(std::ostream& o, const SyntaxError& e) { return o << e.to_string(); }

/// The value of the spec type `SyntaxError` (the value of the `error` symbol in actions, and of ERROR
/// tokens): a `SyntaxError` whose strings are in the arena.
struct ErrorValue {
    Loc loc;
    std::string_view message;
    List<std::string_view> expected;
    std::string_view found;
    // #if locale
    /// Internal: the message for `message_in`, its template and arguments
    std::string_view ty_source = {};
    // #end

    /// A copy of an error in the arena.
    static ErrorValue of(Arena& a, const SyntaxError& e) {
        std::string_view* p = e.expected.empty() ? nullptr : a.alloc_n<std::string_view>(e.expected.size());
        for (size_t i = 0; i < e.expected.size(); i++) new (p + i) std::string_view(a.str(e.expected[i]));
        ErrorValue v{e.loc, a.str(e.message), List<std::string_view>(p, e.expected.size()), a.str(e.found)};
        // #if locale
        v.ty_source = a.str(e.ty_source);
        // #end
        return v;
    }
    /// The error with strings of its own.
    SyntaxError to_error() const {
        SyntaxError e{loc, std::string(message), std::vector<std::string>(expected.begin(), expected.end()), std::string(found)};
        // #if locale
        e.ty_source = std::string(ty_source);
        // #end
        return e;
    }
    // #if locale
    /// `SyntaxError::message_in`
    std::string message_in(std::string_view locale) const { return to_error().message_in(locale); }
    // #end
    /// `line:col: message`
    std::string to_string() const { return ::POLYPACT_NS::to_string(loc.start) + ": " + std::string(message); }
};

inline bool operator==(const ErrorValue& a, const ErrorValue& b) {
    return a.loc == b.loc && a.message == b.message && a.expected == b.expected && a.found == b.found;
}
inline bool operator!=(const ErrorValue& a, const ErrorValue& b) { return !(a == b); }

/// The error half of a `Result`: `return Err<std::string>{"message"};`, or `err("message")`.
template <class E>
struct Err {
    E error;
};

/// An error message for `Result<T, std::string>` (what extern functions return to report an error).
inline Err<std::string> err(std::string message) { return Err<std::string>{std::move(message)}; }

/// A value or an error, without exceptions.
template <class T, class E>
class Result {
public:
    Result(T value) : v_(std::in_place_index<0>, std::move(value)) {}
    template <class F>
    Result(Err<F> e) : v_(std::in_place_index<1>, E(std::move(e.error))) {}

    bool ok() const { return v_.index() == 0; }
    explicit operator bool() const { return ok(); }
    /// The value (only if `ok()`).
    T& value() { return *std::get_if<0>(&v_); }
    const T& value() const { return *std::get_if<0>(&v_); }
    T& operator*() { return value(); }
    const T& operator*() const { return value(); }
    T* operator->() { return &value(); }
    const T* operator->() const { return &value(); }
    /// The error (only if `!ok()`).
    const E& error() const { return *std::get_if<1>(&v_); }

private:
    std::variant<T, E> v_;
};

/// The level of a report of a `#[check]` function (SARIF's levels; 1 is kept for `note`).
enum class Level { None = 0, Warning = 2, Error = 3 };

/// `none`, `warning` or `error`
inline const char* level_name(Level l) {
    switch (l) {
    case Level::None: return "none";
    case Level::Warning: return "warning";
    case Level::Error: return "error";
    }
    return "none";
}

/// The level named `none`, `warning` or `error`
inline std::optional<Level> level_from_name(std::string_view s) {
    for (Level l : {Level::None, Level::Warning, Level::Error})
        if (s == level_name(l)) return l;
    return std::nullopt;
}

inline std::ostream& operator<<(std::ostream& o, Level l) { return o << level_name(l); }

/// A `diagnostic` declaration: its code ("" if it has none) and its name in kebab-case (`duplicate-case`).
struct DiagnosticInfo {
    const char* code;
    const char* name;
};

/// What a `#[check]` function reported (`error(d, msg, loc: l)`): the level (never `None`), the
/// diagnostic if one was given (`D` is the spec's `Diagnostic` type, a value in the arena), the
/// message and where.
template <class D = Unit>
struct Report {
    Level level = Level::Error;
    std::optional<D> diagnostic;
    std::string message;
    Loc loc;
    // #if locale
    /// Internal: the message for `message_in`, its template and arguments
    std::string ty_source = {};
    // #end
    // #if locale

    /// `SyntaxError::message_in`
    std::string message_in(std::string_view locale) const { return ty_message_in(ty_source, locale); }
    // #end
};

/// Why there is no value: the syntax errors, or, if there are none, reports of the `#[check]` function
/// of which one at least is an error. It does not refer to the arena, which may be gone where it is
/// caught.
class ParseError : public std::exception {
public:
    std::vector<SyntaxError> errors;
    std::vector<Report<DiagnosticInfo>> diagnostics;

    ParseError(std::vector<SyntaxError> e, std::vector<Report<DiagnosticInfo>> d);
    /// The first error as `line:col: message`, and how many more there are (` (and 2 more errors)`)
    const std::string& to_string() const { return what_; }
    const char* what() const noexcept override { return what_.c_str(); }
    // #if locale
    /// `to_string()` in a language of `LOCALES`
    std::string message_in(std::string_view locale) const { return ty_message_in(ty_source_, locale); }
    // #end

private:
    std::string what_;
    // #if locale
    std::string ty_source_;
    // #end
};

inline std::ostream& operator<<(std::ostream& o, const ParseError& e) { return o << e.to_string(); }

/// Internal: the entry of a diagnostic in `DIAGNOSTICS`
inline std::optional<DiagnosticInfo> ty_info(const Unit&) { return std::nullopt; }

//@if kept
/// A piece of the input that a `skip` with a name matched. `kind` is a `TOK_*` constant; the text is in the
/// arena.
struct SkippedText {
    int kind = 0;
    std::string_view text;
    Loc loc;
};

/// What the skips with names matched, in input order. `before` and `after` look it up by the tokens around
/// it.
class SkippedList {
public:
    const std::vector<SkippedText>& items() const { return items_; }
    std::vector<SkippedText>::const_iterator begin() const { return items_.begin(); }
    std::vector<SkippedText>::const_iterator end() const { return items_.end(); }
    size_t size() const { return items_.size(); }
    bool empty() const { return items_.empty(); }

    /// What was skipped right before `loc`, the location of a token or phrase: since the token before it.
    std::vector<SkippedText> before(Loc loc) const { return find(true, loc.start.offset); }
    /// What was skipped right after `loc`, the location of a token or phrase: up to the next token.
    std::vector<SkippedText> after(Loc loc) const { return find(false, loc.end.offset); }

private:
    friend struct TyLexer;
    std::vector<SkippedText> items_;
    // For each, where the token before it ends and the one after it starts
    std::vector<std::pair<size_t, size_t>> gaps_;
    // The end of the last token, and how many of the gaps have both ends
    size_t end_ = 0, closed_ = 0;

    std::vector<SkippedText> find(bool before, size_t offset) const;
    void add(int kind, std::string_view text, Loc loc);
    void token(Loc loc);
};

//@end
/// What a parse gives: the value and what is wrong with the input. A parser goes on after an error to
/// find the others, so `errors` has all it found, in input order. There is a value beside them only if
/// the grammar says how to go on with one (`error` rules, `#[repair]`). `diagnostics` holds what the
/// start rule's `#[check]` function reported, in the order it reported them. The value and the
/// diagnostics live in the arena.
template <class T, class D = Unit>
struct Parsed {
    std::optional<T> value;
    std::vector<SyntaxError> errors;
    std::vector<Report<D>> diagnostics;
    //@if kept
    /// What the skips with names matched, such as comments: up to where the parser stopped. Empty if the
    /// tokens come from elsewhere.
    SkippedList skipped;

    /// What was skipped right before `loc`, the location of a token or phrase: since the token before it.
    std::vector<SkippedText> skipped_before(Loc loc) const { return skipped.before(loc); }
    /// What was skipped right after `loc`, the location of a token or phrase: up to the next token.
    std::vector<SkippedText> skipped_after(Loc loc) const { return skipped.after(loc); }
    //@end

    /// Whether there are neither syntax errors nor error-level reports. There is a value then.
    bool ok() const {
        for (const auto& r : diagnostics)
            if (r.level == Level::Error) return false;
        return errors.empty();
    }
    /// The value if all is `ok`, else what is wrong. Warnings beside a value are not in it: see
    /// `diagnostics`.
    Result<T, ParseError> into_result() const {
        if (ok()) return *value;
        return Err<ParseError>{error()};
    }
#if defined(__cpp_exceptions) || defined(__EXCEPTIONS)
    /// The same, but what is wrong is thrown.
    T value_or_throw() const {
        if (!ok()) throw error();
        return *value;
    }
#endif

private:
    ParseError error() const {
        std::vector<Report<DiagnosticInfo>> ds;
        for (const auto& r : diagnostics) {
            ds.push_back(Report<DiagnosticInfo>{r.level, r.diagnostic ? ty_info(*r.diagnostic) : std::nullopt, r.message, r.loc});
            // #if locale
            ds.back().ty_source = r.ty_source;
            // #end
        }
        return ParseError(errors, std::move(ds));
    }
};

// Canonical S-expressions (identical across target languages; automatic locations are omitted).
// `ty_sexp(out, v)` appends the S-expression of `v` to `out`; use `to_sexp(v)`.
void ty_sexp(std::string& o, int64_t v);
void ty_sexp(std::string& o, double v);
void ty_sexp(std::string& o, bool v);
void ty_sexp(std::string& o, std::string_view v);
void ty_sexp(std::string& o, Unit v);
void ty_sexp(std::string& o, const Loc& v);
void ty_sexp(std::string& o, const SyntaxError& v);
void ty_sexp(std::string& o, const ErrorValue& v);
template <class T>
void ty_sexp(std::string& o, const List<T>& v);
template <class T>
void ty_sexp(std::string& o, const std::optional<T>& v);
template <class... T>
void ty_sexp(std::string& o, const std::tuple<T...>& v);
template <class TyK, class TyV>
void ty_sexp(std::string& o, const Map<TyK, TyV>& v);

template <class T>
void ty_sexp(std::string& o, const List<T>& v) {
    o += '[';
    for (size_t i = 0; i < v.size(); i++) {
        if (i) o += ' ';
        ty_sexp(o, v[i]);
    }
    o += ']';
}

template <class T>
void ty_sexp(std::string& o, const std::optional<T>& v) {
    if (!v) {
        o += "None";
        return;
    }
    o += "(Some ";
    ty_sexp(o, *v);
    o += ')';
}

template <class Tuple, size_t... I>
void ty_sexp_tuple(std::string& o, const Tuple& v, std::index_sequence<I...>) {
    o += "#(";
    ((o += (I == 0 ? "" : " "), ty_sexp(o, std::get<I>(v))), ...);
    o += ')';
}

template <class... T>
void ty_sexp(std::string& o, const std::tuple<T...>& v) {
    ty_sexp_tuple(o, v, std::index_sequence_for<T...>{});
}

template <class TyK, class TyV>
void ty_sexp(std::string& o, const Map<TyK, TyV>& v) {
    o += "(Map";
    for (const auto& [k, x] : v.entries()) {
        o += " (";
        ty_sexp(o, k);
        o += ' ';
        ty_sexp(o, x);
        o += ')';
    }
    o += ')';
}

/// The canonical S-expression of a value (as in every target language).
template <class T>
std::string to_sexp(const T& v) {
    std::string o;
    ty_sexp(o, v);
    return o;
}

/// At the top level an option is shown as its value (which may be an option).
template <class T>
std::string to_sexp(const std::optional<T>& v) {
    if (!v) return "None";
    std::string o;
    ty_sexp(o, *v);
    return o;
}

// Deep copies into another arena (`to_owned`). The generated types add their own overloads.
inline int64_t ty_copy(Arena&, int64_t v) { return v; }
inline double ty_copy(Arena&, double v) { return v; }
inline bool ty_copy(Arena&, bool v) { return v; }
inline Unit ty_copy(Arena&, Unit v) { return v; }
inline Loc ty_copy(Arena&, const Loc& v) { return v; }
inline std::string_view ty_copy(Arena& a, std::string_view v) { return a.str(v); }
template <class T>
List<T> ty_copy(Arena& a, const List<T>& v);
template <class T>
std::optional<T> ty_copy(Arena& a, const std::optional<T>& v);
template <class... T>
std::tuple<T...> ty_copy(Arena& a, const std::tuple<T...>& v);
template <class TyK, class TyV>
Map<TyK, TyV> ty_copy(Arena& a, const Map<TyK, TyV>& v);
inline ErrorValue ty_copy(Arena& a, const ErrorValue& v);

template <class T>
List<T> ty_copy(Arena& a, const List<T>& v) {
    if (v.empty()) return List<T>();
    T* p = a.alloc_n<T>(v.size());
    for (size_t i = 0; i < v.size(); i++) new (p + i) T(ty_copy(a, v[i]));
    return List<T>(p, v.size());
}

template <class T>
std::optional<T> ty_copy(Arena& a, const std::optional<T>& v) {
    if (!v) return std::nullopt;
    return std::optional<T>(ty_copy(a, *v));
}

template <class... T>
std::tuple<T...> ty_copy(Arena& a, const std::tuple<T...>& v) {
    return std::apply([&](const T&... xs) { return std::tuple<T...>(ty_copy(a, xs)...); }, v);
}

template <class TyK, class TyV>
Map<TyK, TyV> ty_copy(Arena& a, const Map<TyK, TyV>& v) {
    Map<TyK, TyV> r;
    for (const auto& [k, x] : v.entries()) r = r.set(a, ty_copy(a, k), ty_copy(a, x));
    return r;
}

inline ErrorValue ty_copy(Arena& a, const ErrorValue& v) {
    return ErrorValue{v.loc, a.str(v.message), ty_copy(a, v.expected), a.str(v.found)};
}

// Whether a value lies in the arena, as far as its first pointers tell (for assertions). Strings are
// not looked at: they may have static storage. The generated types add their own overloads.
template <class T>
std::enable_if_t<std::is_arithmetic_v<T> || std::is_enum_v<T>, bool> ty_in(const Arena&, const T&) { return true; }
inline bool ty_in(const Arena&, const Unit&) { return true; }
inline bool ty_in(const Arena&, const Loc&) { return true; }
inline bool ty_in(const Arena&, std::string_view) { return true; }
inline bool ty_in(const Arena& a, const ErrorValue& v) { return v.expected.empty() || a.contains(v.expected.begin()); }
template <class T>
bool ty_in(const Arena& a, const List<T>& v) { return v.empty() || a.contains(v.begin()); }
template <class TyK, class TyV>
bool ty_in(const Arena& a, const Map<TyK, TyV>& v) { return v.ty_in_arena(a); }
template <class T>
bool ty_in(const Arena& a, const std::optional<T>& v);
template <class... T>
bool ty_in(const Arena& a, const std::tuple<T...>& v);

template <class T>
bool ty_in(const Arena& a, const std::optional<T>& v) { return !v || ty_in(a, *v); }
template <class... T>
bool ty_in(const Arena& a, const std::tuple<T...>& v) {
    return std::apply([&](const T&... xs) { return (ty_in(a, xs) && ...); }, v);
}

// The arena of `Owned` values, shared by reference counting
struct TyOwnedBox {
    std::atomic<size_t> rc;
    Arena arena;
};

/// A value together with an arena of its own, shared by its copies through a reference count: it stays
/// valid as long as any copy lives, whatever happens to the arena it came from. `to_owned(v)` makes
/// one; `Owned<T>::adopt(std::move(arena), v)` takes over an arena without copying. `sub(part)` gives
/// a part of the value that shares the arena. Copies may be used, sent to and destroyed in several
/// threads, unless the value holds a `Map`, which two threads must not even read at the same time.
/// `get()`, `*` and `->` refer into the `Owned`, so a temporary one has none of them.
template <class T>
class Owned {
public:
    Owned() = default;
    Owned(const Owned& o) : box_(o.box_), value_(o.value_) { retain(); }
    Owned(Owned&& o) noexcept : box_(o.box_), value_(o.value_) { o.box_ = nullptr; }
    Owned& operator=(Owned o) noexcept {
        std::swap(box_, o.box_);
        std::swap(value_, o.value_);
        return *this;
    }
    ~Owned() {
        if (box_ && box_->rc.fetch_sub(1, std::memory_order_acq_rel) == 1) delete box_;
    }

    /// Take over the arena, with everything in it. `v` must be a value of that arena (without NDEBUG,
    /// an assertion checks this for nodes, lists and maps); one of another arena dangles once
    /// that arena is gone.
    static Owned adopt(Arena&& a, const T& v) {
        assert(ty_in(a, v) && "adopt: the value is not in the arena");
        Owned r;
        r.box_ = new TyOwnedBox{{1}, std::move(a)};
        r.value_ = v;
        return r;
    }
    const T& get() const& { return value_; }
    const T& operator*() const& { return value_; }
    const T* operator->() const& { return &value_; }
    const T& get() const&& = delete;
    const T& operator*() const&& = delete;
    const T* operator->() const&& = delete;
    /// A part of this value, sharing the arena. `part` must be in the arena of this value, as for
    /// `adopt`.
    template <class U>
    Owned<U> sub(const U& part) const {
        assert((!box_ || ty_in(box_->arena, part)) && "sub: the part is not in the value's arena");
        Owned<U> r;
        r.box_ = box_;
        r.value_ = part;
        r.retain();
        return r;
    }

private:
    template <class U>
    friend class Owned;
    TyOwnedBox* box_ = nullptr;
    T value_{};

    void retain() const {
        if (box_) box_->rc.fetch_add(1, std::memory_order_relaxed);
    }
};

/// A copy of v in a new arena of its own, for keeping it after its arena is reset or destroyed.
template <class T>
Owned<T> to_owned(const T& v) {
    Arena a;
    T c = ty_copy(a, v);
    return Owned<T>::adopt(std::move(a), c);
}

// Internal: declared here for the generated types, defined in the source file.
struct TyFrame;
struct TyErrList;
struct TyParseTables;
struct TyBuilder;
using TyBuilderPtr = const TyBuilder*;

/// Internal: how `StackValue` holds a T. A value larger than 32 bytes is stored in the arena and held
/// by pointer, so `StackValue` (on the parser's stack and in every token) stays small.
template <class T>
struct TyBox {
    const T* p;
};
template <class T>
inline constexpr bool ty_boxed = (sizeof(T) > 32);
template <class T>
using TyStored = std::conditional_t<ty_boxed<T>, TyBox<T>, T>;
