//! Built-in property animation descriptors.

/// An animatable built-in widget field.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnimSlot {
    BgColor,
    BorderColor,
    BorderWidth,
    BorderRadius,
    TextColor,
    ButtonNormalColor,
    TranslateX,
    TranslateY,
    ScaleX,
    ScaleY,
    RotateDeg,
    Width,
    Height,
    MinWidth,
    MaxWidth,
    MinHeight,
    MaxHeight,
    Left,
    Top,
    RowGap,
    ColumnGap,
    FontSize,
    Opacity,
}

/// Slot ID, canonical authoring key, and any shorthand keys including the slot.
pub const ANIM_SLOTS: &[(AnimSlot, &str, &[&str])] = &[
    (AnimSlot::BgColor, "bg_color", &[]),
    (AnimSlot::BorderColor, "border_color", &[]),
    (AnimSlot::BorderWidth, "border_width", &[]),
    (AnimSlot::BorderRadius, "border_radius", &[]),
    (AnimSlot::TextColor, "text_color", &[]),
    (AnimSlot::ButtonNormalColor, "normal_color", &[]),
    (AnimSlot::TranslateX, "translate_x", &["translate"]),
    (AnimSlot::TranslateY, "translate_y", &["translate"]),
    (AnimSlot::ScaleX, "scale_x", &["scale"]),
    (AnimSlot::ScaleY, "scale_y", &["scale"]),
    (AnimSlot::RotateDeg, "rotate_deg", &["rotate"]),
    (AnimSlot::Width, "width", &["frame"]),
    (AnimSlot::Height, "height", &["frame"]),
    (AnimSlot::MinWidth, "min_width", &[]),
    (AnimSlot::MaxWidth, "max_width", &[]),
    (AnimSlot::MinHeight, "min_height", &[]),
    (AnimSlot::MaxHeight, "max_height", &[]),
    (AnimSlot::Left, "left", &[]),
    (AnimSlot::Top, "top", &[]),
    (AnimSlot::RowGap, "row_gap", &["gap"]),
    (AnimSlot::ColumnGap, "column_gap", &["gap"]),
    (AnimSlot::FontSize, "font_size", &[]),
    (AnimSlot::Opacity, "opacity", &[]),
];

impl AnimSlot {
    pub const COUNT: usize = ANIM_SLOTS.len();

    pub fn from_u8(id: u8) -> Option<Self> {
        ANIM_SLOTS.get(usize::from(id)).map(|entry| entry.0)
    }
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
