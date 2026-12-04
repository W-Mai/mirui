//! Wire codes of the image composite modes.

use crate::wire::wire_enum;

wire_enum!(CompositeMode {
    SourceOver,
    Add,
    Screen,
    Multiply,
    Darken,
    Lighten,
    Difference,
});

impl CompositeMode {
    /// Lowercase spelling used by the `vector!` macro.
    pub const fn token(self) -> &'static str {
        match self {
            Self::SourceOver => "source_over",
            Self::Add => "add",
            Self::Screen => "screen",
            Self::Multiply => "multiply",
            Self::Darken => "darken",
            Self::Lighten => "lighten",
            Self::Difference => "difference",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|mode| mode.token() == token)
    }
}
