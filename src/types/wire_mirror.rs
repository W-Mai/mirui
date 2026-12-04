/// Converts between a native unit enum and its schema wire table. Fails to compile
/// when the two declare different variants or a different order.
macro_rules! wire_mirror {
    ($native:ident = $wire:ty { $($variant:ident),+ $(,)? }) => {
        const _: () = {
            type Wire = $wire;
            $(assert!($native::$variant as u8 == Wire::$variant as u8);)+

            impl From<Wire> for $native {
                fn from(value: Wire) -> Self {
                    match value {
                        $(Wire::$variant => Self::$variant),+
                    }
                }
            }

            impl From<$native> for Wire {
                fn from(value: $native) -> Self {
                    match value {
                        $($native::$variant => Self::$variant),+
                    }
                }
            }
        };
    };
}

pub(crate) use wire_mirror;
