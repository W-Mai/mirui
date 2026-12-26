use alloc::vec::Vec;

use crate::types::{Dimension, Fixed, Rect};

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
    pub top: Dimension,
}

impl LayoutStyle {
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
            || matches!(self.top, Dimension::Em(_))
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
        self.top = self.top.resolve_em(line_height);
        self.column_gap = self.column_gap.resolve_em(line_height);
        self.row_gap = self.row_gap.resolve_em(line_height);
        self.padding.top = self.padding.top.resolve_em(line_height);
        self.padding.right = self.padding.right.resolve_em(line_height);
        self.padding.bottom = self.padding.bottom.resolve_em(line_height);
        self.padding.left = self.padding.left.resolve_em(line_height);
    }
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

pub struct LayoutNode {
    pub style: LayoutStyle,
    pub children: Vec<LayoutNode>,
    pub rect: Rect,
    pub(crate) border_inset: Fixed,
    pub(crate) scrollbar_inset_right: Fixed,
    pub(crate) scrollbar_inset_bottom: Fixed,
    intrinsic_width: Fixed,
    intrinsic_height: Fixed,
    content_width: Fixed,
    content_height: Fixed,
    pub(crate) min_content_width: Fixed,
    pub(crate) wrap_main_size: Fixed,
    pub(crate) flags: LayoutFlags,
}

impl LayoutNode {
    pub fn new(style: LayoutStyle) -> Self {
        Self {
            style,
            children: Vec::new(),
            rect: Rect::ZERO,
            border_inset: Fixed::ZERO,
            scrollbar_inset_right: Fixed::ZERO,
            scrollbar_inset_bottom: Fixed::ZERO,
            intrinsic_width: Fixed::ZERO,
            intrinsic_height: Fixed::ZERO,
            content_width: Fixed::ZERO,
            content_height: Fixed::ZERO,
            min_content_width: Fixed::ZERO,
            wrap_main_size: Fixed::ZERO,
            flags: LayoutFlags::default(),
        }
    }

    #[inline]
    pub(crate) const fn intrinsic_width(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_INTRINSIC_WIDTH) {
            Some(self.intrinsic_width)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn intrinsic_height(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_INTRINSIC_HEIGHT) {
            Some(self.intrinsic_height)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn content_width(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_CONTENT_WIDTH) {
            Some(self.content_width)
        } else {
            None
        }
    }

    #[inline]
    pub(crate) const fn content_height(&self) -> Option<Fixed> {
        if self.flags.contains(LayoutFlags::HAS_CONTENT_HEIGHT) {
            Some(self.content_height)
        } else {
            None
        }
    }

    #[cfg(kani)]
    #[inline]
    pub(crate) fn set_intrinsic_width(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.intrinsic_width = v;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, true);
            }
            None => {
                self.intrinsic_width = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, false);
            }
        }
    }

    #[cfg(kani)]
    #[inline]
    pub(crate) fn set_intrinsic_height_opt(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.intrinsic_height = v;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, true);
            }
            None => {
                self.intrinsic_height = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, false);
            }
        }
    }

    #[inline]
    pub(crate) fn set_content_width(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.content_width = v;
                self.flags.set(LayoutFlags::HAS_CONTENT_WIDTH, true);
            }
            None => {
                self.content_width = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_CONTENT_WIDTH, false);
            }
        }
    }

    #[inline]
    pub(crate) fn set_content_height(&mut self, value: Option<Fixed>) {
        match value {
            Some(v) => {
                self.content_height = v;
                self.flags.set(LayoutFlags::HAS_CONTENT_HEIGHT, true);
            }
            None => {
                self.content_height = Fixed::ZERO;
                self.flags.set(LayoutFlags::HAS_CONTENT_HEIGHT, false);
            }
        }
    }

    #[inline]
    pub(crate) fn clear_content_measure(&mut self) {
        self.content_width = Fixed::ZERO;
        self.content_height = Fixed::ZERO;
        self.flags.set(LayoutFlags::HAS_CONTENT_WIDTH, false);
        self.flags.set(LayoutFlags::HAS_CONTENT_HEIGHT, false);
    }

    pub(crate) fn measured_width(&self) -> Option<Fixed> {
        self.content_width().or(self.intrinsic_width())
    }

    pub(crate) fn measured_height(&self) -> Option<Fixed> {
        self.content_height().or(self.intrinsic_height())
    }

    pub fn add_child(&mut self, child: LayoutNode) {
        self.children.push(child);
    }

    #[inline]
    pub(crate) fn padding_rect(&self) -> Rect {
        self.rect.inset_uniform(self.border_inset)
    }

    #[inline]
    pub(crate) fn static_inset_x(&self) -> Fixed {
        let static_px = |d: Dimension| match d {
            Dimension::Px(v) => v.max(Fixed::ZERO),
            _ => Fixed::ZERO,
        };
        static_px(self.style.padding.left)
            + static_px(self.style.padding.right)
            + self.border_inset.max(Fixed::ZERO) * Fixed::from_int(2)
            + self.scrollbar_inset_right.max(Fixed::ZERO)
    }

    #[inline]
    pub(crate) fn static_inset_y(&self) -> Fixed {
        let static_px = |d: Dimension| match d {
            Dimension::Px(v) => v.max(Fixed::ZERO),
            _ => Fixed::ZERO,
        };
        static_px(self.style.padding.top)
            + static_px(self.style.padding.bottom)
            + self.border_inset.max(Fixed::ZERO) * Fixed::from_int(2)
            + self.scrollbar_inset_bottom.max(Fixed::ZERO)
    }

    pub(crate) fn content_rect(&self) -> Rect {
        let Rect { x, y, w, h } = self.rect;
        let bw = self.border_inset.max(Fixed::ZERO);
        let padding = self.style.padding;
        let left = padding.left.resolve(w).unwrap_or(Fixed::ZERO) + bw;
        let right = padding.right.resolve(w).unwrap_or(Fixed::ZERO)
            + bw
            + self.scrollbar_inset_right.max(Fixed::ZERO);
        let top = padding.top.resolve(h).unwrap_or(Fixed::ZERO) + bw;
        let bottom = padding.bottom.resolve(h).unwrap_or(Fixed::ZERO)
            + bw
            + self.scrollbar_inset_bottom.max(Fixed::ZERO);
        Rect {
            x: x + left,
            y: y + top,
            w: (w - left - right).max(Fixed::ZERO),
            h: (h - top - bottom).max(Fixed::ZERO),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_intrinsic_size(&mut self, width: Fixed, height: Fixed) {
        self.intrinsic_width = width;
        self.intrinsic_height = height;
        self.flags.set(LayoutFlags::HAS_INTRINSIC_WIDTH, true);
        self.flags.set(LayoutFlags::HAS_INTRINSIC_HEIGHT, true);
    }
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
