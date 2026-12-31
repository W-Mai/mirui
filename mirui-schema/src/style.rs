//! Style field descriptors and bitmask abstraction.

use core::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleTarget {
    Common = 0,
    Layout = 1,
    Text = 2,
    Button = 3,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleConvert {
    Plain = 0,
    Color = 1,
    OptionalColor = 2,
    FontStack = 3,
    FontSize = 4,
    Dimension = 5,
    Fixed = 6,
    FlexFactor = 7,
    OptionalAlign = 8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleBinding {
    None,
    Reactive(&'static str),
    Responsive(&'static str),
    Both(&'static str),
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleChange {
    Visual = 0,
    Layout = 1,
    FontStack = 2,
    FontSize = 3,
    TextColor = 4,
}

/// Bitset over [`StyleFieldId`], replacing raw `u64` masks in style authoring,
/// class reconciliation, and VM style patching.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct StyleFieldMask(u64);

impl StyleFieldMask {
    pub const EMPTY: Self = Self(0);

    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u64 {
        self.0
    }

    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub const fn contains(self, other: Self) -> bool {
        (self.0 & other.0) == other.0
    }

    pub const fn intersects(self, other: Self) -> bool {
        (self.0 & other.0) != 0
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn intersection(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    pub const fn difference(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    pub const fn complement(self) -> Self {
        Self(!self.0)
    }
}

impl BitOr for StyleFieldMask {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        self.union(rhs)
    }
}

impl BitOrAssign for StyleFieldMask {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for StyleFieldMask {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        self.intersection(rhs)
    }
}

impl BitAndAssign for StyleFieldMask {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for StyleFieldMask {
    type Output = Self;

    fn not(self) -> Self::Output {
        self.complement()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyleFieldSpec {
    pub id: StyleFieldId,
    pub key: &'static str,
    pub aliases: &'static [&'static str],
    pub target: StyleTarget,
    pub ty: &'static str,
    pub convert: StyleConvert,
    pub binding: StyleBinding,
    pub change: StyleChange,
}

macro_rules! define_style_fields {
    ($( $id:ident : $target:ident $key:ident $(($($alias:literal),+))?: $ty:ty => $convert:ident, $binding:expr $(, $change:ident)? );+ $(;)?) => {
        #[repr(u8)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum StyleFieldId {
            $($id,)+
        }

        impl StyleFieldId {
            pub const COUNT: usize = [$(Self::$id),+].len();

            pub const fn bit(self) -> StyleFieldMask {
                StyleFieldMask::from_raw(1u64 << (self as u8))
            }

            pub const fn raw_bit(self) -> u64 {
                1u64 << (self as u8)
            }

            pub const fn from_u8(value: u8) -> Option<Self> {
                $(if value == Self::$id as u8 {
                    return Some(Self::$id);
                })+
                None
            }

            pub const fn spec(self) -> &'static StyleFieldSpec {
                &STYLE_FIELDS[self as usize]
            }

            /// Whether native `ui!` / `style!` rejects a bare float literal for this field.
            #[doc(hidden)]
            pub const fn rejects_float_literal(self) -> bool {
                matches!(self, Self::Padding)
                    || matches!(
                        self.spec().convert,
                        StyleConvert::Dimension | StyleConvert::FontSize
                    )
            }
        }

        pub const STYLE_FIELDS: &[StyleFieldSpec] = &[
            $(StyleFieldSpec {
                id: StyleFieldId::$id,
                key: stringify!($key),
                aliases: define_style_fields!(@aliases $($($alias),+)?),
                target: StyleTarget::$target,
                ty: stringify!($ty),
                convert: StyleConvert::$convert,
                binding: $binding,
                change: define_style_fields!(@change $target $($change)?),
            },)+
        ];
    };
    (@change $target:ident $change:ident) => { StyleChange::$change };
    (@change Layout) => { StyleChange::Layout };
    (@change Text) => { StyleChange::Layout };
    (@change $target:ident) => { StyleChange::Visual };
    (@aliases $($alias:literal),+) => { &[$($alias),+] };
    (@aliases) => { &[] };
}

use StyleBinding::{Both, None as Static, Reactive, Responsive};

define_style_fields! {
    BgColor: Common bg_color: Option<ThemedColor> => OptionalColor, Both("BackgroundColor");
    BorderColor: Common border_color: Option<ThemedColor> => OptionalColor, Both("BorderColor");
    BorderWidth: Common border_width: Fixed => Fixed, Both("BorderWidth"), Layout;
    BorderRadius: Common border_radius: Fixed => Fixed, Both("BorderRadius"), Visual;
    TextColor: Common text_color: Option<ThemedColor> => OptionalColor, Both("TextColor"), TextColor;
    FontStack: Common font_stack("font"): Option<FontStack> => FontStack, Static, FontStack;
    FontSize: Common font_size: FontSize => FontSize, Both("FontSize"), FontSize;
    ClipChildren: Common clip_children: bool => Plain, Both("ClipChildren"), Layout;
    Direction: Layout direction: FlexDirection => Plain, Both("Direction");
    Wrap: Layout wrap: FlexWrap => Plain, Both("FlexWrap");
    Justify: Layout justify: JustifyContent => Plain, Both("JustifyContent");
    Align: Layout align: AlignItems => Plain, Both("AlignItems");
    AlignSelf: Layout align_self: Option<AlignItems> => OptionalAlign, Both("AlignSelf");
    Padding: Layout padding: Padding => Plain, Both("Padding");
    RowGap: Layout row_gap("gap"): Dimension => Dimension, Both("RowGap");
    ColumnGap: Layout column_gap("gap"): Dimension => Dimension, Both("ColumnGap");
    Width: Layout width: Dimension => Dimension, Both("Width");
    MinWidth: Layout min_width: Dimension => Dimension, Both("MinWidth");
    MaxWidth: Layout max_width: Dimension => Dimension, Both("MaxWidth");
    Height: Layout height: Dimension => Dimension, Both("Height");
    MinHeight: Layout min_height: Dimension => Dimension, Both("MinHeight");
    MaxHeight: Layout max_height: Dimension => Dimension, Both("MaxHeight");
    Grow: Layout grow: Fixed => FlexFactor, Both("Grow");
    Shrink: Layout shrink: Fixed => FlexFactor, Both("Shrink");
    Position: Layout position: Position => Plain, Both("Position");
    Left: Layout left: Dimension => Dimension, Both("Left");
    Right: Layout right: Dimension => Dimension, Both("Right");
    Top: Layout top: Dimension => Dimension, Both("Top");
    Bottom: Layout bottom: Dimension => Dimension, Both("Bottom");
    Paragraph: Text paragraph("line_height", "text_align", "text_wrap", "overflow", "max_lines"): ParagraphStyle => Plain, Both("Paragraph");
    NormalColor: Button normal_color: ThemedColor => Color, Both("ButtonNormalColor");
    PressedColor: Button pressed_color: ThemedColor => Color, Static;
    PressedTextColor: Button pressed_text_color: Option<ThemedColor> => OptionalColor, Static;
}

impl StyleFieldMask {
    /// Bitmask of all `Common` and `Layout` style fields.
    pub const COMMON: Self = {
        let mut mask = 0u64;
        let mut i = 0;
        while i < STYLE_FIELDS.len() {
            match STYLE_FIELDS[i].target {
                StyleTarget::Common | StyleTarget::Layout => {
                    mask |= STYLE_FIELDS[i].id.raw_bit();
                }
                StyleTarget::Text | StyleTarget::Button => {}
            }
            i += 1;
        }
        Self(mask)
    };
}

pub fn fields_by_name(name: &str) -> impl Iterator<Item = &'static StyleFieldSpec> + '_ {
    STYLE_FIELDS
        .iter()
        .filter(move |field| field.key == name || field.aliases.contains(&name))
}

pub fn field_by_key(key: &str) -> Option<&'static StyleFieldSpec> {
    STYLE_FIELDS.iter().find(|field| field.key == key)
}

pub fn common_field_names() -> impl Iterator<Item = &'static str> {
    STYLE_FIELDS
        .iter()
        .filter(|field| matches!(field.target, StyleTarget::Common | StyleTarget::Layout))
        .flat_map(|field| core::iter::once(field.key).chain(field.aliases.iter().copied()))
        .chain(["frame", "inset", "aspect_ratio"])
}

pub fn property_for_style_attr(widget: &str, name: &str, responsive: bool) -> Option<&'static str> {
    let field = field_by_key(name)?;
    let allowed = match field.target {
        StyleTarget::Common | StyleTarget::Layout => true,
        target => crate::widget::widget_by_name(widget)
            .is_some_and(|desc| desc.supports_style_target(target)),
    };
    if !allowed {
        return None;
    }
    match (field.binding, responsive) {
        (Both(name), _) | (Reactive(name), false) | (Responsive(name), true) => Some(name),
        _ => None,
    }
}

pub fn is_display_style_property(property: &str) -> bool {
    STYLE_FIELDS.iter().any(|field| match field.binding {
        Both(name) | Reactive(name) => name == property,
        _ => false,
    })
}

/// Static common presets shared by construction, style restoration and the
/// declaration parser. Each entry contains only fields of the layout.
#[doc(hidden)]
#[macro_export]
macro_rules! common_presets {
    ($emit:ident)=> {
        $emit! {
            /// Fill both width and height (`width: Dimension::FULL, height: Dimension::FULL`).
            FILL Fill { width:Dimension::FULL, height:Dimension::FULL }
            /// Fill parent width (`width: Dimension::FULL`).
            FILL_W FillW { width:Dimension::FULL }
            /// Fill parent height (`height: Dimension::FULL`).
            FILL_H FillH { height:Dimension::FULL }
            /// Grow into remaining main-axis space while allowing shrinking to zero (`grow: 1, min_width: 0, min_height: 0`).
            EXPAND Expand { grow:Fixed::ONE, min_width:Dimension::ZERO, min_height:Dimension::ZERO }
            /// Absolute full-bleed overlay (`position: Absolute, left: 0, top: 0, width: FULL, height: FULL`).
            OVERLAY Overlay { position:Position::Absolute, left:Dimension::ZERO, top:Dimension::ZERO, width:Dimension::FULL, height:Dimension::FULL }
            /// Center children along both axes (`align: Center, justify: Center`).
            CENTER Center { align:AlignItems::Center, justify:JustifyContent::Center }
            /// Prevent shrinking along the flex main axis (`shrink: 0`).
            FIXED Fixed { shrink:Fixed::ZERO }
        }
    }
}
