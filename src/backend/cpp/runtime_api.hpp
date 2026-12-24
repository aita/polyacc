// ---------------------------------------------------------------------------
// polypact runtime (C++17): tokens and the checkpoint API. Generated code; do not edit.
// ---------------------------------------------------------------------------

/// The semantic value of a stack entry or a token as a T, or null if it holds another type.
template <class T>
const T* value_as(const StackValue& v) {
    if constexpr (ty_boxed<T>) {
        const TyBox<T>* b = std::get_if<TyBox<T>>(&v);
        return b ? b->p : nullptr;
    } else {
        return std::get_if<T>(&v);
    }
}

/// One token. `kind` is a `TOK_*` constant; kind 1 (ERROR) carries a `SyntaxError`.
struct Token {
    int kind = 0;
    StackValue value;
    Loc loc;
    /// The lexeme, in the arena (or wherever the caller's tokens keep it)
    std::string_view text;
};

/// One stack entry: the LR state, the grammar symbol it was entered on, its value and location.
struct StackElement {
    size_t state = 0;
    const char* symbol = "";
    StackValue value;
    Loc loc;
};

/// An LR(0) item: production number and dot position.
struct LrItem {
    size_t production = 0;
    size_t dot = 0;
    const char* lhs = "";
    std::vector<const char*> rhs;

    /// `lhs -> a . b`
    std::string to_string() const;
};

/// Parser state. It is persistent: copying is cheap and a saved state can be resumed at any time.
/// It refers to the arena and the externs it was started with, which must outlive it.
class Env {
public:
    size_t state() const;
    /// The token being decided on, if any.
    const std::optional<Token>& lookahead() const { return ty_lookahead; }
    /// Errors reported so far, in input order.
    std::vector<SyntaxError> errors() const;
    /// Names of the terminals that are `acceptable` now (excluding error).
    std::vector<std::string> expected_tokens() const;
    /// Whether feeding terminal `kind` next leads to at least one shift (or accept). True also if
    /// that is not known after 1000 reductions.
    //@fx
    /// Guards are not evaluated: it is true if some guarded or plain occurrence of the token fits.
    //@end
    bool acceptable(int kind) const;
    /// Top of the stack, or nothing if the stack holds only the start state.
    std::optional<StackElement> top() const;
    /// This state with the top stack entry removed, or nothing if the stack holds only the start state.
    std::optional<Env> pop() const;
    /// Stack entries from bottom to top (the start state is not included).
    std::vector<StackElement> stack() const;
    /// Kernel LR(0) items of a state (the current state by default).
    std::vector<LrItem> items(std::optional<size_t> state = std::nullopt) const;
    /// A production as a completed item (the dot at the end), e.g. that of `AboutToReduce`.
    LrItem production(size_t p) const;
    //@fx
    /// The states of the handlers
    const TyStates& states() const { return ty_states; }
    //@end

    // Internal
    const TyParseTables* ty_tables = nullptr;
    std::shared_ptr<const TyFrame> ty_top;
    std::optional<Token> ty_lookahead;
    const Externs* ty_externs = nullptr;
    Arena* ty_arena = nullptr;
    uint32_t ty_max_depth = 1000;
    size_t ty_err_shifts = 0;
    size_t ty_nest = 0;
    std::shared_ptr<const TyErrList> ty_errors;
    //@fx
    TyStates ty_states = {};
    // The terminal as which the lookahead is read, plus 1 (0: that is not decided yet)
    int ty_read = 0;
    // The parser before the first reduction that it made only because guarded readings of the lookahead
    // make it: if the token turns out to be plain, the error is about this state
    std::shared_ptr<const Env> ty_before;
    //@end
};

/// The parser needs the next token (see `Checkpoint::offer`).
struct InputNeeded {
    Env env;
};

/// A token (or the error symbol) is about to be shifted.
struct Shifting {
    Env before;
    Env after;
};

/// A production is about to be reduced.
struct AboutToReduce {
    Env env;
    size_t production = 0;
};

/// An error was detected; `resume()` performs yacc-style recovery (no repairs). `error` is the error this step
/// reports, or nothing when the report is suppressed (fewer than 3 tokens shifted since the
/// previous error) or was already made by the lexer.
struct HandlingError {
    Env env;
    std::optional<SyntaxError> error;
    // Internal: the value of the error symbol to shift, the production whose action failed (or -1),
    // whose right-hand side is dropped first, and whether the lookahead is a lexer error token to
    // consume
    SyntaxError ty_info;
    int ty_reduce = -1;
    bool ty_consume = false;
};

/// The input was accepted.
struct Accepted {
    StackValue value;
    std::vector<SyntaxError> errors;
    //@fx
    /// The states of the handlers at the end
    TyStates states = {};
    //@end
};

/// Recovery failed. `error` is the first reported error.
struct Rejected {
    SyntaxError error;
    std::vector<SyntaxError> errors;
};

/// One step of the parser (Menhir's checkpoints). Inspect it with `is<C>()`, `get_if<C>()` or
/// `std::visit(f, cp.variant())`.
class Checkpoint {
public:
    using Variant = std::variant<InputNeeded, Shifting, AboutToReduce, HandlingError, Accepted, Rejected>;

    Checkpoint(Variant v) : v_(std::move(v)) {}

    const Variant& variant() const { return v_; }
    template <class C>
    bool is() const { return std::holds_alternative<C>(v_); }
    template <class C>
    const C* get_if() const { return std::get_if<C>(&v_); }

    /// Feed the next token (only on `InputNeeded`).
    Checkpoint offer(Token tok) const;
    /// This parser (only on `InputNeeded`) with another limit of how deep values may be nested, as
    /// `ParseOptions::max_depth`.
    Checkpoint with_max_depth(size_t max_depth) const;
    /// Continue (only on `Shifting`, `AboutToReduce` and `HandlingError`).
    Checkpoint resume() const;

private:
    Variant v_;
};
