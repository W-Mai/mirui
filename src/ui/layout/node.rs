use alloc::vec::Vec;

use crate::ecs::Entity;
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
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LayoutFlags(u8);

impl LayoutFlags {
    pub(crate) const FLEX_WIDTH: u8 = 1 << 0;
    pub(crate) const FLEX_HEIGHT: u8 = 1 << 1;
    pub(crate) const CLAMP_AUTO_WIDTH: u8 = 1 << 2;
    pub(crate) const SCROLLS_X: u8 = 1 << 3;
    pub(crate) const COMPRESSIBLE_WIDTH: u8 = 1 << 4;

    #[inline]
    pub(crate) const fn contains(self, bit: u8) -> bool {
        self.0 & bit != 0
    }

    #[inline]
    pub(crate) fn set(&mut self, bit: u8, enabled: bool) {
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
    pub(crate) entity: Option<Entity>,
    pub(crate) intrinsic_width: Option<Fixed>,
    pub(crate) intrinsic_height: Option<Fixed>,
    pub(crate) content_width: Option<Fixed>,
    pub(crate) content_height: Option<Fixed>,
    pub(crate) min_content_width: Fixed,
    pub(crate) flags: LayoutFlags,
}

impl LayoutNode {
    pub fn new(style: LayoutStyle) -> Self {
        Self {
            style,
            children: Vec::new(),
            rect: Rect::ZERO,
            entity: None,
            intrinsic_width: None,
            intrinsic_height: None,
            content_width: None,
            content_height: None,
            min_content_width: Fixed::ZERO,
            flags: LayoutFlags::default(),
        }
    }

    pub(crate) fn measured_width(&self) -> Option<Fixed> {
        self.content_width.or(self.intrinsic_width)
    }

    pub(crate) fn measured_height(&self) -> Option<Fixed> {
        self.content_height.or(self.intrinsic_height)
    }

    pub fn add_child(&mut self, child: LayoutNode) {
        self.children.push(child);
    }

    pub(crate) fn content_rect(&self) -> Rect {
        let Rect { x, y, w, h } = self.rect;
        let padding = self.style.padding;
        let left = padding.left.resolve(w).unwrap_or(Fixed::ZERO);
        let right = padding.right.resolve(w).unwrap_or(Fixed::ZERO);
        let top = padding.top.resolve(h).unwrap_or(Fixed::ZERO);
        let bottom = padding.bottom.resolve(h).unwrap_or(Fixed::ZERO);
        Rect {
            x: x + left,
            y: y + top,
            w: (w - left - right).max(Fixed::ZERO),
            h: (h - top - bottom).max(Fixed::ZERO),
        }
    }

    pub(crate) fn set_intrinsic_height(&mut self, height: Fixed) {
        self.intrinsic_height = Some(height);
    }

    pub(crate) fn set_intrinsic_size(&mut self, width: Fixed, height: Fixed) {
        self.intrinsic_width = Some(width);
        self.intrinsic_height = Some(height);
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
