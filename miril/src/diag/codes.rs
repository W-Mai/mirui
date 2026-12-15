//! Error codes. Every rejected construct carries one code and one alternative
//! that compiles in dynamic modules.

/// A stable diagnostic code with its default alternative.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Code {
    id: &'static str,
    help: Option<&'static str>,
}

impl Code {
    pub const fn as_str(self) -> &'static str {
        self.id
    }

    pub const fn default_help(self) -> Option<&'static str> {
        self.help
    }
}

macro_rules! codes {
    ($($name:ident = $id:literal $(, help = $help:literal)?;)*) => {
        $(pub const $name: Code = Code { id: $id, help: codes!(@help $($help)?) };)*
        /// Every code, for documentation and tests.
        pub const ALL: &[Code] = &[$($name),*];
    };
    (@help $help:literal) => { Some($help) };
    (@help) => { None };
}

codes! {
    // Parsing and module graph.
    PARSE = "M0001";
    MODULE_NOT_FOUND = "M0002", help = "add the submodule file next to its parent, or declare it inline with `mod name { .. }`";

    // Name resolution.
    UNRESOLVED_NAME = "M0100";
    UNRESOLVED_IMPORT = "M0101";
    DUPLICATE_DEFINITION = "M0102";
    NOT_A_TYPE = "M0103";
    NOT_A_VALUE = "M0104";
    PRIVATE_ITEM = "M0105";
    UNKNOWN_EXTERN = "M0106", help = "framework and extension types come from the API catalog; register the extension with `--extension` or use a type defined in this module";

    // Types and inference.
    TYPE_MISMATCH = "M0200";
    TYPE_ANNOTATIONS_NEEDED = "M0201", help = "add a type annotation, e.g. `let x: i32 = ..`";
    UNKNOWN_TYPE = "M0202";
    WRONG_ARG_COUNT = "M0203";
    NO_FIELD = "M0204";
    NO_METHOD = "M0205";
    NOT_CALLABLE = "M0206";
    BAD_OPERANDS = "M0207";
    LITERAL_OUT_OF_RANGE = "M0208";
    INVALID_CAST = "M0209";
    NOT_A_PLACE = "M0210";
    IMMUTABLE_ASSIGN = "M0211", help = "declare the binding with `let mut`";
    MISSING_FIELD = "M0212";
    BREAK_OUTSIDE_LOOP = "M0213";
    NON_EXHAUSTIVE = "M0214", help = "add a `_ => ..` arm";
    REFUTABLE_PATTERN = "M0215", help = "use `if let` or `let .. else { .. }`";
    QUESTION_MARK_CONTEXT = "M0216", help = "`?` needs the function to return `Option` or `Result` of the same kind";
    AMBIGUOUS_NUMERIC = "M0217", help = "give the literal a suffix such as `2i32`, or annotate the binding";
    TRAIT_ITEM_MISSING = "M0218";
    NOT_CONST = "M0219", help = "call only `const fn` functions and use literal operands inside `const` and `static` items";
    CONST_EVAL = "M0220";
    MACRO_EXPANSION = "M0221";
    TRAIT_BOUND = "M0222", help = "add the missing bound to the generic parameter, or implement the trait for the type";
    IMPL_MISMATCH = "M0223", help = "write the impl item exactly as the trait declares it: same kind, generic parameters, parameter and return types, and no extra bounds";
    CLOSURE_BORROW = "M0224", help = "copy what the closure needs into a local before the call, or use it only inside the closure";
    USE_AFTER_MOVE = "M0225", help = "borrow the value (`&x`) instead of moving it, call `.clone()` where it is moved, or assign it a new value before using it again";
    MOVE_OUT_OF_BORROW = "M0226", help = "borrow the value instead of moving it, or `.clone()` it";
    BORROW_CONFLICT = "M0227", help = "end the other borrow before this use (use it last before here), or `.clone()` what it reads";
    EVENT_NOT_INSTALLABLE = "M0228", help = "`on` installs a handler of a bubbling event only for a gesture (`Tap`, `LongPress`, `Drag*`, `Pinch`, `Rotate`); give the event a notification route to handle it with `on`";
    DUPLICATE_WIDGET_ID = "M0229", help = "remove the fixed id from a reusable widget, or give each mounted instance a unique id";

    // Rejected constructs (design §6, marked ↪).
    GENERICS = "M0300", help = "write the function or type for each concrete type it is used with";
    LIFETIMES = "M0301", help = "pass values by value, or borrow `&'static` constant tables";
    DYN_TRAIT = "M0302", help = "dispatch with an `enum` that has one variant per implementation and `match` on it";
    IMPL_TRAIT = "M0303", help = "name the concrete type, or dispatch with an `enum`";
    BOX_RC_CELL = "M0304", help = "store the value directly (move semantics copy it) or keep shared state in a `#[model]` field";
    STATIC_MUT = "M0305", help = "keep mutable global state in a `#[model]` struct";
    REF_IN_STRUCT = "M0306", help = "store the value itself in the struct";
    RETURN_LOCAL_REF = "M0307", help = "return the value itself";
    ESCAPING_CLOSURE = "M0308", help = "define a named `fn` and pass it as a `fn` pointer";
    UNSAFE = "M0309", help = "dynamic modules cannot use `unsafe`; move this code into a host extension crate";
    PRINT_MACRO = "M0310", help = "log through the host logging interface";
    UNBOUNDED_ITERATOR = "M0311", help = "consume the iterator chain where it is built, e.g. `for x in a.iter().map(..)` or `.collect::<Vec<_>>()`";
    UNSUPPORTED_ITER_ADAPTER = "M0312", help = "write the loop explicitly with `for` and `if`";
    ASYNC = "M0313", help = "dynamic modules run synchronously; split the work over timers or systems";
    UNSUPPORTED_EXPR = "M0314", help = "rewrite with `if`, `match`, `loop` and plain function calls";
    UNSUPPORTED_ITEM = "M0315", help = "move this item into a host extension crate";
    UNSUPPORTED_PATTERN = "M0316", help = "match with literal, binding, tuple, struct or enum patterns";
    I128 = "M0317", help = "use `i64` or `u64`";
    UNSUPPORTED_DERIVE = "M0318", help = "derive only `Clone`, `Copy`, `PartialEq`, `Eq`, `PartialOrd`, `Ord`, `Default` or `Debug`, and implement other traits by hand";
    TRAIT_OBJECT_GENERIC_METHOD = "M0319", help = "call the method on a concrete type";
    UNSUPPORTED_METHOD = "M0320";
    LET_CHAIN = "M0321", help = "nest the conditions: `if let .. = .. { if cond { .. } }`";
    RAW_POINTER = "M0322", help = "use references or indices into arrays";
    EXTERN_CRATE = "M0323", help = "import framework items with `use mirui::..` or register the extension crate";
    UNION = "M0324", help = "use an `enum` with one variant per case";
    ASSOC_TYPE = "M0325", help = "use the concrete type directly";
    CLOSURE_CAPTURE_MUT = "M0326", help = "loop with `for` and update the variable in the loop body";
    LABELED_BLOCK = "M0327", help = "use `loop { .. break 'label value; }`";
    ERASED_NOT_PLAIN = "M0328", help = "pass a plain key instead, such as an enum or a `u32` id, and look the text, list or object up from it where the page is built";
}
