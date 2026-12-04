//! Built-in font token names.

use crate::wire::wire_enum;

wire_enum!(
    /// A `FontToken` variant other than `Custom`.
    BuiltinFontToken {
        Default,
        Heading,
        Mono,
    }
);

impl BuiltinFontToken {
    /// Name carried by the string form of the `font` property.
    pub const fn token(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Heading => "heading",
            Self::Mono => "mono",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|font| font.token() == token)
    }
}
