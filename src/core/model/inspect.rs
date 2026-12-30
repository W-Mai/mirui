//! Zero-VM opt-in reflection trait for AOT `#[model(inspect)]` live diagnostics.
//!
//! Models that omit `#[model(inspect)]` incur zero code-size or runtime overhead.

use alloc::string::String;

/// Re-exported `alloc::string::String` for `#[model(inspect)]` expansions in crates
/// that do not declare `extern crate alloc;`.
#[doc(hidden)]
pub type InspectString = String;

use crate::types::{Color, Fixed};

/// Wire-compatible scalar field kind exposed by [`InspectModel`].
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectFieldKind {
    Bool = 1,
    I32 = 2,
    Fixed = 3,
    Str = 4,
}

impl InspectFieldKind {
    pub const fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Bool),
            2 => Some(Self::I32),
            3 => Some(Self::Fixed),
            4 => Some(Self::Str),
            _ => None,
        }
    }
}

/// Static descriptor for one inspectable field on an AOT model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InspectFieldInfo {
    pub name: &'static str,
    pub kind: InspectFieldKind,
    pub writable: bool,
}

/// Borrowed scalar/string field value exchanged with diagnostic tooling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectVal<'a> {
    Bool(bool),
    I32(i32),
    FixedBits(i32),
    Str(&'a str),
}

/// Structured failure returned by [`InspectModel::write_field`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectError {
    NotFound,
    InvalidType,
    ReadOnly,
    Unavailable,
}

/// Opt-in runtime field inspection and mutation for AOT models without `mirvm`.
pub trait InspectModel: 'static {
    fn type_name(&self) -> &'static str;
    fn field_count(&self) -> u16;
    fn field_info(&self, idx: u16) -> Option<InspectFieldInfo>;
    fn read_field<'a>(&self, idx: u16, scratch: &'a mut String) -> Option<InspectVal<'a>>;
    fn write_field(&self, idx: u16, val: InspectVal<'_>) -> Result<(), InspectError>;
}

/// Helper trait used by `#[model(inspect)]` to read/write supported field types.
#[doc(hidden)]
pub trait InspectFieldValue {
    const KIND: InspectFieldKind;

    fn read_inspect<'a>(&self, scratch: &'a mut String) -> InspectVal<'a>;
    fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError>;
}

impl InspectFieldValue for bool {
    const KIND: InspectFieldKind = InspectFieldKind::Bool;

    fn read_inspect<'a>(&self, _scratch: &'a mut String) -> InspectVal<'a> {
        InspectVal::Bool(*self)
    }

    fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError> {
        match val {
            InspectVal::Bool(b) => {
                *self = b;
                Ok(())
            }
            _ => Err(InspectError::InvalidType),
        }
    }
}

impl InspectFieldValue for i32 {
    const KIND: InspectFieldKind = InspectFieldKind::I32;

    fn read_inspect<'a>(&self, _scratch: &'a mut String) -> InspectVal<'a> {
        InspectVal::I32(*self)
    }

    fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError> {
        match val {
            InspectVal::I32(v) => {
                *self = v;
                Ok(())
            }
            _ => Err(InspectError::InvalidType),
        }
    }
}

macro_rules! impl_int_inspect {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl InspectFieldValue for $ty {
                const KIND: InspectFieldKind = InspectFieldKind::I32;

                fn read_inspect<'a>(&self, _scratch: &'a mut String) -> InspectVal<'a> {
                    InspectVal::I32(i32::try_from(*self).unwrap_or(i32::MAX))
                }

                fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError> {
                    match val {
                        InspectVal::I32(v) => {
                            *self = <$ty>::try_from(v).map_err(|_| InspectError::InvalidType)?;
                            Ok(())
                        }
                        _ => Err(InspectError::InvalidType),
                    }
                }
            }
        )+
    };
}

// Note: unsigned integer types wider than `i31` (specifically `u32`) saturate to
// `i32::MAX` on read because `InspectFieldKind::I32` carries signed 32-bit wire values.
impl_int_inspect!(i8, u8, i16, u16, u32);

impl InspectFieldValue for Fixed {
    const KIND: InspectFieldKind = InspectFieldKind::Fixed;

    fn read_inspect<'a>(&self, _scratch: &'a mut String) -> InspectVal<'a> {
        InspectVal::FixedBits(self.to_bits())
    }

    fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError> {
        match val {
            InspectVal::FixedBits(bits) => {
                *self = Fixed::from_bits(bits);
                Ok(())
            }
            InspectVal::I32(n) => {
                let checked = Fixed::checked_ratio(n, 1).ok_or(InspectError::InvalidType)?;
                *self = checked;
                Ok(())
            }
            _ => Err(InspectError::InvalidType),
        }
    }
}

impl InspectFieldValue for String {
    const KIND: InspectFieldKind = InspectFieldKind::Str;

    fn read_inspect<'a>(&self, scratch: &'a mut String) -> InspectVal<'a> {
        scratch.clear();
        scratch.push_str(self);
        InspectVal::Str(scratch.as_str())
    }

    fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError> {
        match val {
            InspectVal::Str(s) => {
                self.clear();
                self.push_str(s);
                Ok(())
            }
            _ => Err(InspectError::InvalidType),
        }
    }
}

impl InspectFieldValue for Color {
    const KIND: InspectFieldKind = InspectFieldKind::Str;

    fn read_inspect<'a>(&self, scratch: &'a mut String) -> InspectVal<'a> {
        use core::fmt::Write as _;
        scratch.clear();
        let _ = write!(
            scratch,
            "#{:02x}{:02x}{:02x}{:02x}",
            self.r, self.g, self.b, self.a
        );
        InspectVal::Str(scratch.as_str())
    }

    fn write_inspect(&mut self, val: InspectVal<'_>) -> Result<(), InspectError> {
        let InspectVal::Str(s) = val else {
            return Err(InspectError::InvalidType);
        };
        let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
        if !hex.is_ascii() {
            return Err(InspectError::InvalidType);
        }
        let parse_pair = |slice: &str| u8::from_str_radix(slice, 16).ok();
        match hex.len() {
            6 => {
                let (Some(r), Some(g), Some(b)) = (
                    parse_pair(&hex[0..2]),
                    parse_pair(&hex[2..4]),
                    parse_pair(&hex[4..6]),
                ) else {
                    return Err(InspectError::InvalidType);
                };
                *self = Color::rgb(r, g, b);
                Ok(())
            }
            8 => {
                let (Some(r), Some(g), Some(b), Some(a)) = (
                    parse_pair(&hex[0..2]),
                    parse_pair(&hex[2..4]),
                    parse_pair(&hex[4..6]),
                    parse_pair(&hex[6..8]),
                ) else {
                    return Err(InspectError::InvalidType);
                };
                *self = Color::rgba(r, g, b, a);
                Ok(())
            }
            _ => Err(InspectError::InvalidType),
        }
    }
}
