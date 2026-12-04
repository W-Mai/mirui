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

pub(crate) use wire_enum;
