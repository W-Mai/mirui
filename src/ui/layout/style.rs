//! Core layout style types, flags, and deterministic style hashing.

use crate::types::{Dimension, Fixed};

use super::tree::LayoutInsets;

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    Column,
    Stack,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum FlexWrap {
    #[default]
    NoWrap,
    Wrap,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum JustifyContent {
    #[default]
    FlexStart,
    FlexEnd,
    Center,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AlignItems {
    #[default]
    FlexStart,
    FlexEnd,
    Center,
    Stretch,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Position {
    #[default]
    Flex,
    Absolute,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayoutStyle {
    pub direction: FlexDirection,
    pub wrap: FlexWrap,
    pub justify: JustifyContent,
    pub align: AlignItems,
    pub align_self: Option<AlignItems>,
    pub padding: Padding,
    pub row_gap: Dimension,
    pub column_gap: Dimension,
    pub width: Dimension,
    pub min_width: Dimension,
    pub max_width: Dimension,
    pub height: Dimension,
    pub min_height: Dimension,
    pub max_height: Dimension,
    pub grow: Fixed,
    pub shrink: Fixed,
    pub position: Position,
    pub left: Dimension,
    pub right: Dimension,
    pub top: Dimension,
    pub bottom: Dimension,
}

const _: () = assert!(core::mem::size_of::<LayoutStyle>() == 144);

impl LayoutStyle {
    pub fn with_align_self(mut self, align: AlignItems) -> Self {
        self.align_self = Some(align);
        self
    }

    pub fn with_right(mut self, right: impl Into<Dimension>) -> Self {
        self.right = right.into();
        self
    }

    pub fn with_bottom(mut self, bottom: impl Into<Dimension>) -> Self {
        self.bottom = bottom.into();
        self
    }

    pub fn with_inset(mut self, inset: impl Into<Dimension>) -> Self {
        let inset = inset.into();
        self.left = inset;
        self.right = inset;
        self.top = inset;
        self.bottom = inset;
        self
    }

    pub fn with_inset_hv(
        mut self,
        horizontal: impl Into<Dimension>,
        vertical: impl Into<Dimension>,
    ) -> Self {
        let horizontal = horizontal.into();
        let vertical = vertical.into();
        self.left = horizontal;
        self.right = horizontal;
        self.top = vertical;
        self.bottom = vertical;
        self
    }

    pub fn with_wrap(mut self, wrap: FlexWrap) -> Self {
        self.wrap = wrap;
        self
    }

    pub fn with_gap(mut self, gap: impl Into<Dimension>) -> Self {
        let gap = gap.into();
        self.row_gap = gap;
        self.column_gap = gap;
        self
    }

    pub fn with_row_gap(mut self, gap: impl Into<Dimension>) -> Self {
        self.row_gap = gap.into();
        self
    }

    pub fn with_column_gap(mut self, gap: impl Into<Dimension>) -> Self {
        self.column_gap = gap.into();
        self
    }

    pub fn with_min_width(mut self, width: impl Into<Dimension>) -> Self {
        self.min_width = width.into();
        self
    }

    pub fn with_max_width(mut self, width: impl Into<Dimension>) -> Self {
        self.max_width = width.into();
        self
    }

    pub fn with_min_height(mut self, height: impl Into<Dimension>) -> Self {
        self.min_height = height.into();
        self
    }

    pub fn with_max_height(mut self, height: impl Into<Dimension>) -> Self {
        self.max_height = height.into();
        self
    }

    pub fn with_shrink(mut self, shrink: impl Into<Fixed>) -> Self {
        self.shrink = shrink.into();
        self
    }

    #[inline]
    pub(crate) fn has_em(&self) -> bool {
        matches!(self.width, Dimension::Em(_))
            || matches!(self.height, Dimension::Em(_))
            || matches!(self.min_width, Dimension::Em(_))
            || matches!(self.max_width, Dimension::Em(_))
            || matches!(self.min_height, Dimension::Em(_))
            || matches!(self.max_height, Dimension::Em(_))
            || matches!(self.left, Dimension::Em(_))
            || matches!(self.right, Dimension::Em(_))
            || matches!(self.top, Dimension::Em(_))
            || matches!(self.bottom, Dimension::Em(_))
            || matches!(self.column_gap, Dimension::Em(_))
            || matches!(self.row_gap, Dimension::Em(_))
            || self.padding.has_em()
    }

    #[inline]
    pub(crate) fn resolve_em(&mut self, line_height: Fixed) {
        self.width = self.width.resolve_em(line_height);
        self.height = self.height.resolve_em(line_height);
        self.min_width = self.min_width.resolve_em(line_height);
        self.max_width = self.max_width.resolve_em(line_height);
        self.min_height = self.min_height.resolve_em(line_height);
        self.max_height = self.max_height.resolve_em(line_height);
        self.left = self.left.resolve_em(line_height);
        self.right = self.right.resolve_em(line_height);
        self.top = self.top.resolve_em(line_height);
        self.bottom = self.bottom.resolve_em(line_height);
        self.column_gap = self.column_gap.resolve_em(line_height);
        self.row_gap = self.row_gap.resolve_em(line_height);
        self.padding.top = self.padding.top.resolve_em(line_height);
        self.padding.right = self.padding.right.resolve_em(line_height);
        self.padding.bottom = self.padding.bottom.resolve_em(line_height);
        self.padding.left = self.padding.left.resolve_em(line_height);
    }
}

pub(crate) static DEFAULT_LAYOUT_STYLE: LayoutStyle = LayoutStyle {
    direction: FlexDirection::Row,
    wrap: FlexWrap::NoWrap,
    justify: JustifyContent::FlexStart,
    align: AlignItems::FlexStart,
    align_self: None,
    padding: Padding::ZERO,
    row_gap: Dimension::Auto,
    column_gap: Dimension::Auto,
    width: Dimension::Auto,
    min_width: Dimension::Auto,
    max_width: Dimension::Auto,
    height: Dimension::Auto,
    min_height: Dimension::Auto,
    max_height: Dimension::Auto,
    grow: Fixed::ZERO,
    shrink: Fixed::ZERO,
    position: Position::Flex,
    left: Dimension::Auto,
    right: Dimension::Auto,
    top: Dimension::Auto,
    bottom: Dimension::Auto,
};

/// Sparse aspect-ratio constraint (`width / height`) stored in Q24.8 fixed-point.
///
/// Ordinary widgets without an aspect ratio pay 0 bytes. When one axis resolves
/// to a definite size and the other is `Dimension::Auto`, the solver derives the
/// `Auto` axis in a single pass (`height = width / ratio` or `width = height * ratio`).
/// Non-positive values are inactive.
#[mirui::native(component)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AspectRatio(pub Fixed);

impl crate::ecs::Component for AspectRatio {}

#[mirui::native]
impl AspectRatio {
    /// Inactive aspect ratio (`0`, no constraint).
    pub const NONE: Self = Self(Fixed::ZERO);

    /// Square `1:1` aspect ratio.
    pub const SQUARE: Self = Self(Fixed::ONE);

    /// Construct from a Q24.8 [`Fixed`] ratio (`width / height`). Non-positive values are inactive.
    #[inline]
    pub const fn from_fixed(ratio: Fixed) -> Self {
        if ratio.to_bits() > 0 {
            Self(ratio)
        } else {
            Self::NONE
        }
    }

    /// Construct `width / height` in pure integer Q24.8 math (no float or 128-bit division).
    #[inline]
    pub const fn new(width: i32, height: i32) -> Self {
        if width <= 0 || height <= 0 {
            return Self::NONE;
        }
        match Fixed::checked_ratio(width, height) {
            Some(r) if r.to_bits() > 0 => Self(r),
            _ => Self::NONE,
        }
    }

    /// True when the constraint is positive and active.
    #[inline]
    pub const fn is_active(self) -> bool {
        self.0.to_bits() > 0
    }

    /// Underlying Q24.8 ratio (`width / height`).
    #[inline]
    pub const fn value(self) -> Fixed {
        self.0
    }
}

#[mirui::native]
impl From<Fixed> for AspectRatio {
    #[inline]
    fn from(value: Fixed) -> Self {
        Self::from_fixed(value)
    }
}

#[mirui::native]
impl From<i32> for AspectRatio {
    #[inline]
    fn from(value: i32) -> Self {
        Self::from_fixed(Fixed::from_int(value))
    }
}

#[mirui::native]
impl From<u16> for AspectRatio {
    #[inline]
    fn from(value: u16) -> Self {
        Self::from_fixed(Fixed::from_int(i32::from(value)))
    }
}

#[mirui::native]
impl From<f32> for AspectRatio {
    #[inline]
    fn from(value: f32) -> Self {
        Self::from_fixed(Fixed::from_f32(value))
    }
}

impl From<(i32, i32)> for AspectRatio {
    #[inline]
    fn from((w, h): (i32, i32)) -> Self {
        Self::new(w, h)
    }
}

#[mirui::native]
impl From<AspectRatio> for Fixed {
    #[inline]
    fn from(ratio: AspectRatio) -> Self {
        ratio.0
    }
}

/// Update or remove `entity`'s sparse [`AspectRatio`] component. Returns `true` if changed.
pub(crate) fn set_aspect_ratio(
    world: &mut crate::ecs::World,
    entity: crate::ecs::Entity,
    ratio: Fixed,
) -> bool {
    use crate::ecs::world::ComponentChangeKind;
    if !world.is_alive(entity) {
        return false;
    }
    let next = AspectRatio::from_fixed(ratio);
    let current = world
        .get::<AspectRatio>(entity)
        .copied()
        .unwrap_or(AspectRatio::NONE);
    if current == next {
        return false;
    }
    if !next.is_active() {
        world.remove::<AspectRatio>(entity);
    } else if let Some(slot) =
        world.get_mut_with_change::<AspectRatio>(entity, ComponentChangeKind::Layout)
    {
        *slot = next;
    } else {
        world.insert(entity, next);
    }
    true
}

#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Padding {
    pub top: Dimension,
    pub right: Dimension,
    pub bottom: Dimension,
    pub left: Dimension,
}

#[mirui::native]
impl Padding {
    /// Explicit zero padding on every edge.
    pub const ZERO: Self = Self {
        top: Dimension::ZERO,
        right: Dimension::ZERO,
        bottom: Dimension::ZERO,
        left: Dimension::ZERO,
    };

    /// Uniform padding from a `const`-evaluable [`Dimension`].
    #[inline]
    pub const fn from_dim(v: Dimension) -> Self {
        Self {
            top: v,
            right: v,
            bottom: v,
            left: v,
        }
    }

    /// Symmetric horizontal and vertical padding from `const`-evaluable [`Dimension`] values.
    #[inline]
    pub const fn hv_dim(horizontal: Dimension, vertical: Dimension) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    /// Uniform pixel padding (`const`-evaluable).
    #[inline]
    pub const fn px(v: i32) -> Self {
        Self::from_dim(Dimension::px(v))
    }

    /// Symmetric horizontal and vertical pixel padding (`const`-evaluable).
    #[inline]
    pub const fn hv_px(horizontal: i32, vertical: i32) -> Self {
        Self::hv_dim(Dimension::px(horizontal), Dimension::px(vertical))
    }

    pub fn all(v: impl Into<Dimension>) -> Self {
        Self::from_dim(v.into())
    }

    /// Symmetric horizontal (`left`/`right`) and vertical (`top`/`bottom`) padding.
    pub fn hv(horizontal: impl Into<Dimension>, vertical: impl Into<Dimension>) -> Self {
        Self::hv_dim(horizontal.into(), vertical.into())
    }

    /// Horizontal (`left`/`right`) padding with zero vertical padding.
    pub fn horizontal(v: impl Into<Dimension>) -> Self {
        Self::hv(v, Dimension::ZERO)
    }

    /// Vertical (`top`/`bottom`) padding with zero horizontal padding.
    pub fn vertical(v: impl Into<Dimension>) -> Self {
        Self::hv(Dimension::ZERO, v)
    }

    #[inline]
    pub(crate) const fn has_em(&self) -> bool {
        matches!(self.top, Dimension::Em(_))
            || matches!(self.right, Dimension::Em(_))
            || matches!(self.bottom, Dimension::Em(_))
            || matches!(self.left, Dimension::Em(_))
    }
}

impl<H: Into<Dimension>, V: Into<Dimension>> From<(H, V)> for Padding {
    fn from((horizontal, vertical): (H, V)) -> Self {
        Self::hv(horizontal, vertical)
    }
}

macro_rules! uniform_padding_from {
    ($($ty:ty),* $(,)?) => {$(
        #[mirui::native]
        impl From<$ty> for Padding {
            fn from(value: $ty) -> Self {
                Self::from_dim(Dimension::from(value))
            }
        }
    )*};
}

uniform_padding_from!(Dimension, Fixed, i32, u16);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LayoutFlags(u16);

impl LayoutFlags {
    pub(crate) const FLEX_WIDTH: u16 = 1 << 0;
    pub(crate) const FLEX_HEIGHT: u16 = 1 << 1;
    pub(crate) const CLAMP_AUTO_WIDTH: u16 = 1 << 2;
    pub(crate) const SCROLLS_X: u16 = 1 << 3;
    pub(crate) const COMPRESSIBLE_WIDTH: u16 = 1 << 4;
    pub(crate) const HAS_INTRINSIC_WIDTH: u16 = 1 << 5;
    pub(crate) const HAS_INTRINSIC_HEIGHT: u16 = 1 << 6;
    pub(crate) const HAS_CONTENT_WIDTH: u16 = 1 << 7;
    pub(crate) const HAS_CONTENT_HEIGHT: u16 = 1 << 8;
    pub(crate) const HAS_WRAP_MAIN: u16 = 1 << 9;
    pub(crate) const WAS_ABSOLUTE: u16 = 1 << 10;
    pub(crate) const WAS_FLEXIBLE: u16 = 1 << 11;

    #[inline]
    pub(crate) const fn contains(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    #[inline]
    pub(crate) fn set(&mut self, bit: u16, enabled: bool) {
        if enabled {
            self.0 |= bit;
        } else {
            self.0 &= !bit;
        }
    }
}

const HASH_K: u64 = 0x517c_c1b7_2722_0a95;

#[inline(always)]
pub(crate) const fn mix_hash(acc: u64, word: u64) -> u64 {
    (acc.rotate_left(5) ^ word).wrapping_mul(HASH_K)
}

#[inline(always)]
pub(crate) const fn dim_word(dim: Dimension) -> u64 {
    match dim {
        Dimension::Auto => 0,
        Dimension::Content => 1,
        Dimension::Px(v) => 2 | ((v.to_bits() as u32 as u64) << 3),
        Dimension::Percent(v) => 3 | ((v.to_bits() as u32 as u64) << 3),
        Dimension::Em(v) => 4 | ((v.to_bits() as u32 as u64) << 3),
    }
}

#[inline(always)]
const fn non_neg_fixed_bits(value: Fixed) -> u64 {
    let bits = value.to_bits();
    if bits > 0 { bits as u32 as u64 } else { 0 }
}

/// Deterministic 64-bit hash covering every field of [`LayoutStyle`].
#[cfg(any(test, kani))]
#[inline]
pub(crate) const fn hash_layout_style(style: &LayoutStyle) -> u64 {
    hash_layout_style_with_insets(style, LayoutInsets::ZERO)
}

/// Deterministic 64-bit hash covering every field of [`LayoutStyle`] and [`LayoutInsets`].
#[inline]
pub(crate) const fn hash_layout_style_with_insets(
    style: &LayoutStyle,
    insets: LayoutInsets,
) -> u64 {
    hash_layout_style_with_extras(style, insets, None)
}

/// Deterministic 64-bit hash covering [`LayoutStyle`], [`LayoutInsets`], and optional sparse [`AspectRatio`].
#[inline]
pub(crate) const fn hash_layout_style_with_extras(
    style: &LayoutStyle,
    insets: LayoutInsets,
    aspect_ratio: Option<Fixed>,
) -> u64 {
    let LayoutStyle {
        direction,
        wrap,
        justify,
        align,
        align_self,
        padding:
            Padding {
                top: pad_top,
                right: pad_right,
                bottom: pad_bottom,
                left: pad_left,
            },
        row_gap,
        column_gap,
        width,
        min_width,
        max_width,
        height,
        min_height,
        max_height,
        grow,
        shrink,
        position,
        left,
        right,
        top,
        bottom,
    } = *style;

    let align_self_bits = match align_self {
        None => 0u64,
        Some(a) => 1u64 + (a as u64),
    };
    let enums = (direction as u64)
        | ((wrap as u64) << 2)
        | ((justify as u64) << 4)
        | ((align as u64) << 8)
        | ((position as u64) << 11)
        | (align_self_bits << 12);
    let flex_factors = (grow.to_bits() as u32 as u64) | ((shrink.to_bits() as u32 as u64) << 32);
    let inset_word_a =
        non_neg_fixed_bits(insets.border) | (non_neg_fixed_bits(insets.scrollbar_right) << 32);
    let ratio_bits = match aspect_ratio {
        Some(r) if r.to_bits() > 0 => r.to_bits() as u32 as u64,
        _ => 0u64,
    };
    let inset_word_b = non_neg_fixed_bits(insets.scrollbar_bottom) | (ratio_bits << 32);

    let mut h = 0x9e37_79b9_7f4a_7c15_u64;
    h = mix_hash(h, enums);
    h = mix_hash(h, flex_factors);
    h = mix_hash(h, dim_word(pad_top));
    h = mix_hash(h, dim_word(pad_right));
    h = mix_hash(h, dim_word(pad_bottom));
    h = mix_hash(h, dim_word(pad_left));
    h = mix_hash(h, dim_word(row_gap));
    h = mix_hash(h, dim_word(column_gap));
    h = mix_hash(h, dim_word(width));
    h = mix_hash(h, dim_word(min_width));
    h = mix_hash(h, dim_word(max_width));
    h = mix_hash(h, dim_word(height));
    h = mix_hash(h, dim_word(min_height));
    h = mix_hash(h, dim_word(max_height));
    h = mix_hash(h, dim_word(left));
    h = mix_hash(h, dim_word(right));
    h = mix_hash(h, dim_word(top));
    h = mix_hash(h, dim_word(bottom));
    h = mix_hash(h, inset_word_a);
    h = mix_hash(h, inset_word_b);

    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    h
}

crate::types::wire_mirror!(
    FlexDirection = mirui_schema::layout::FlexDirection { Row, Column, Stack }
);
crate::types::wire_mirror!(FlexWrap = mirui_schema::layout::FlexWrap { NoWrap, Wrap });
crate::types::wire_mirror!(
    JustifyContent = mirui_schema::layout::JustifyContent {
        FlexStart,
        FlexEnd,
        Center,
        SpaceBetween,
        SpaceAround,
        SpaceEvenly
    }
);
crate::types::wire_mirror!(
    AlignItems = mirui_schema::layout::AlignItems {
        FlexStart,
        FlexEnd,
        Center,
        Stretch
    }
);
crate::types::wire_mirror!(Position = mirui_schema::layout::Position { Flex, Absolute });
