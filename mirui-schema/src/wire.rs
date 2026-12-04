//! Declaration helper for enums whose discriminants are wire codes.

/// Declares a unit enum whose declaration order is its wire encoding.
macro_rules! wire_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident),+ $(,)? }) => {
        $(#[$meta])*
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            /// Every variant, indexed by wire code.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Rust variant names, indexed by wire code.
            pub const NAMES: &'static [&'static str] = &[$(stringify!($variant)),+];

            pub const fn from_u8(raw: u8) -> Option<Self> {
                if (raw as usize) < Self::ALL.len() {
                    Some(Self::ALL[raw as usize])
                } else {
                    None
                }
            }

            /// Rust variant name.
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => stringify!($variant)),+
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.name() == name)
            }
        }
    };
}

/// A [`wire_enum`] whose variants also have a spelling in string form.
macro_rules! token_enum {
    ($(#[$meta:meta])* $name:ident { $($variant:ident => $token:literal),+ $(,)? }) => {
        crate::wire::wire_enum!($(#[$meta])* $name { $($variant),+ });

        impl $name {
            /// String spellings, indexed by wire code.
            pub const TOKENS: &'static [&'static str] = &[$($token),+];

            pub const fn token(self) -> &'static str {
                Self::TOKENS[self as usize]
            }

            pub fn from_token(token: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.token() == token)
            }
        }
    };
}

pub(crate) use token_enum;
pub(crate) use wire_enum;
