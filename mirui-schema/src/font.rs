//! Built-in font token names.

use crate::wire::token_enum;

token_enum!(
    /// A `FontToken` variant other than `Custom`. The token is carried by the string
    /// form of the `font` property.
    BuiltinFontToken {
        Default => "default",
        Heading => "heading",
        Mono => "mono",
    }
);
