//! Wire codes of the image composite modes.

use crate::wire::token_enum;

token_enum!(
    /// The token is the spelling used by the `vector!` macro.
    CompositeMode {
        SourceOver => "source_over",
        Add => "add",
        Screen => "screen",
        Multiply => "multiply",
        Darken => "darken",
        Lighten => "lighten",
        Difference => "difference",
    }
);
