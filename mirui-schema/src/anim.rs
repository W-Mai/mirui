//! Built-in property animation descriptors.

use core::fmt;
use core::str::{FromStr, Split};

use crate::ease::{BUILTIN_EASES, EaseId};
use crate::wire::wire_enum;

wire_enum!(PlayMode {
    Once,
    Loop,
    PingPong,
});

impl PlayMode {
    /// Bytecode operand. Zero is reserved for a motion without an explicit mode.
    pub const fn operand(self) -> u8 {
        self as u8 + 1
    }

    pub const fn from_operand(raw: u8) -> Option<Self> {
        match raw.checked_sub(1) {
            Some(raw) => Self::from_u8(raw),
            None => None,
        }
    }
}

/// Resolves an easing name with or without its `ease_` prefix.
pub fn ease_by_short_name(name: &str) -> Option<EaseId> {
    BUILTIN_EASES.iter().find_map(|&(id, full)| {
        (full == name || full.strip_prefix("ease_") == Some(name)).then_some(id)
    })
}

macro_rules! anim_table {
    ($($id:ident => ($name:literal, $aliases:expr)),+ $(,)?) => {
        /// An animatable built-in widget field.
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum AnimSlot {
            $($id),+
        }

        impl AnimSlot {
            pub const COUNT: usize = ANIM_SLOTS.len();

            pub const fn from_u8(raw: u8) -> Option<Self> {
                match raw {
                    $(raw if raw == Self::$id as u8 => Some(Self::$id),)+
                    _ => None,
                }
            }
        }

        /// Slot ID, canonical authoring key, and any shorthand keys including the slot.
        pub const ANIM_SLOTS: &[(AnimSlot, &str, &[&str])] = &[
            $((AnimSlot::$id, $name, $aliases)),+
        ];
    };
}

anim_table! {
    BgColor => ("bg_color", &[]),
    BorderColor => ("border_color", &[]),
    BorderWidth => ("border_width", &[]),
    BorderRadius => ("border_radius", &[]),
    TextColor => ("text_color", &[]),
    ButtonNormalColor => ("normal_color", &[]),
    TranslateX => ("translate_x", &["translate"]),
    TranslateY => ("translate_y", &["translate"]),
    ScaleX => ("scale_x", &["scale"]),
    ScaleY => ("scale_y", &["scale"]),
    RotateDeg => ("rotate_deg", &["rotate"]),
    Width => ("width", &["frame"]),
    Height => ("height", &["frame"]),
    MinWidth => ("min_width", &[]),
    MaxWidth => ("max_width", &[]),
    MinHeight => ("min_height", &[]),
    MaxHeight => ("max_height", &[]),
    Left => ("left", &["inset"]),
    Right => ("right", &["inset"]),
    Top => ("top", &["inset"]),
    Bottom => ("bottom", &["inset"]),
    RowGap => ("row_gap", &["gap"]),
    ColumnGap => ("column_gap", &["gap"]),
    FontSize => ("font_size", &[]),
    Opacity => ("opacity", &[]),
    OutlineColor => ("outline_color", &[]),
    OutlineWidth => ("outline_width", &[]),
}

/// One value of a comma-separated descriptor string.
trait CommaField: Sized {
    fn read(fields: &mut Split<'_, char>) -> Option<Self>;
}

macro_rules! comma_number {
    ($($ty:ty),+) => {$(
        impl CommaField for $ty {
            fn read(fields: &mut Split<'_, char>) -> Option<Self> {
                fields.next()?.parse().ok()
            }
        }
    )+};
}

comma_number!(u8, u16, i32);

/// Declares the comma-separated string form of a descriptor used inside page
/// transition strings. The listed order is the order of the string; fields
/// after `;` are absent from it.
macro_rules! comma_form {
    ($ty:ident { $first:ident $(, $field:ident)* $(; $($skipped:ident: $value:expr),+)? }) => {
        impl CommaField for $ty {
            fn read(fields: &mut Split<'_, char>) -> Option<Self> {
                Some(Self {
                    $first: CommaField::read(fields)?,
                    $($field: CommaField::read(fields)?,)*
                    $($($skipped: $value,)+)?
                })
            }
        }

        impl fmt::Display for $ty {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.$first, f)?;
                $(write!(f, ",{}", self.$field)?;)*
                Ok(())
            }
        }

        impl FromStr for $ty {
            type Err = ();

            fn from_str(source: &str) -> Result<Self, Self::Err> {
                let mut fields = source.split(',');
                let value = <Self as CommaField>::read(&mut fields).ok_or(())?;
                fields.next().is_none().then_some(value).ok_or(())
            }
        }
    };
}

/// Compact transition descriptor for the bytecode schema.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimTransitionSpec {
    pub kind_or_ease: u8,
    pub pad: u8,
    pub duration_ms: u16,
    pub param_raw: i32,
}

const _: () = assert!(core::mem::size_of::<AnimTransitionSpec>() == 8);

comma_form!(AnimTransitionSpec {
    kind_or_ease,
    duration_ms,
    param_raw;
    pad: 0
});

impl AnimTransitionSpec {
    pub const SPRING: u8 = u8::MAX;

    pub fn is_valid(self) -> bool {
        self.pad == 0
            && (self.kind_or_ease == Self::SPRING
                || (self.param_raw == 0
                    && crate::ease::BUILTIN_EASES
                        .iter()
                        .any(|&(id, _)| id as u8 == self.kind_or_ease)))
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PresencePhase {
    Enter = 0,
    Exit = 1,
}

impl PresencePhase {
    pub const fn from_u8(id: u8) -> Option<Self> {
        match id {
            0 => Some(Self::Enter),
            1 => Some(Self::Exit),
            _ => None,
        }
    }
}

/// Wire descriptor for one presence pose and its transition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PresenceSpec {
    pub transition: AnimTransitionSpec,
    pub mask: u8,
    pub translate_x_raw: i32,
    pub translate_y_raw: i32,
    pub scale_x_raw: i32,
    pub scale_y_raw: i32,
    pub rotate_deg_raw: i32,
    pub opacity: u8,
}

comma_form!(PresenceSpec {
    transition,
    mask,
    translate_x_raw,
    translate_y_raw,
    scale_x_raw,
    scale_y_raw,
    rotate_deg_raw,
    opacity
});

impl PresenceSpec {
    pub const TX: u8 = 1 << 0;
    pub const TY: u8 = 1 << 1;
    pub const SX: u8 = 1 << 2;
    pub const SY: u8 = 1 << 3;
    pub const ROTATE: u8 = 1 << 4;
    pub const OPACITY: u8 = 1 << 5;
    pub const ALL_MASK: u8 = 0x3f;
    pub const IS_EXIT: u8 = 1 << 6;
    pub const IS_UI_LAYER: u8 = 1 << 7;

    pub fn is_valid(self) -> bool {
        self.transition.is_valid()
            && self.mask & !Self::ALL_MASK == 0
            && (self.mask & Self::TX != 0 || self.translate_x_raw == 0)
            && (self.mask & Self::TY != 0 || self.translate_y_raw == 0)
            && (self.mask & Self::SX != 0 || self.scale_x_raw == 0)
            && (self.mask & Self::SY != 0 || self.scale_y_raw == 0)
            && (self.mask & Self::ROTATE != 0 || self.rotate_deg_raw == 0)
            && (self.mask & Self::OPACITY != 0 || self.opacity == 0)
    }
}
