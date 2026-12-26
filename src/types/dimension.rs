use super::Fixed;

/// Dimension specification for layout properties.
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Dimension {
    /// Fixed pixel value
    Px(Fixed),
    /// Percentage of parent size (0-100 stored as Fixed)
    Percent(Fixed),
    /// Determined by layout algorithm
    #[default]
    Auto,
    /// Sized to fit content
    Content,
    /// Relative to inherited typography `line_height` (`1em` = 1× `line_height`,
    /// scaling seamlessly across GUI font sizes, HiDPI, and 1×1 TUI `Native` cells).
    Em(Fixed),
}

const _: () = assert!(core::mem::size_of::<Dimension>() == 8);

#[mirui::native]
impl Dimension {
    /// Zero pixels (`Dimension::px(0)`).
    pub const ZERO: Self = Self::px(0);

    /// Full parent extent (`Dimension::percent(100)`).
    pub const FULL: Self = Self::percent(100);

    /// Half parent extent (`Dimension::percent(50)`).
    pub const HALF: Self = Self::percent(50);

    /// Resolve this dimension to a concrete Fixed value given the parent's size.
    /// - Px: returns the value directly
    /// - Percent: parent_size * percent / 100
    /// - Auto/Content: returns None (caller must handle)
    #[inline(always)]
    #[native(no_panic = "the divisor is the constant 100")]
    pub fn resolve(self, parent_size: Fixed) -> Option<Fixed> {
        match self {
            Self::Px(v) => Some(v),
            Self::Percent(pct) => Some(parent_size * pct / Fixed::from_int(100)),
            Self::Auto | Self::Content | Self::Em(_) => None,
        }
    }

    /// Convert [`Self::Em`] to [`Self::Px`] using the inherited `line_height`;
    /// leaves all other variants unchanged.
    #[inline(always)]
    pub fn resolve_em(self, line_height: Fixed) -> Self {
        match self {
            Self::Em(v) => Self::Px(v * line_height),
            other => other,
        }
    }

    #[inline]
    pub fn resolve_or(self, parent_size: Fixed, default: Fixed) -> Fixed {
        self.resolve(parent_size).unwrap_or(default)
    }

    /// Shorthand: `Dimension::px(100)` == `Dimension::Px(Fixed::from_int(100))`
    #[inline]
    pub const fn px(v: i32) -> Self {
        Self::Px(Fixed::from_int(v))
    }

    /// Shorthand: `Dimension::percent(50)` == `Dimension::Percent(Fixed::from_int(50))`
    #[inline]
    pub const fn percent(v: i32) -> Self {
        Self::Percent(Fixed::from_int(v))
    }

    /// Shorthand: `Dimension::em(2)` == `Dimension::Em(Fixed::from_int(2))`
    #[inline]
    pub const fn em(v: i32) -> Self {
        Self::Em(Fixed::from_int(v))
    }

    /// Shorthand for fractional em units: `Dimension::em_f32(0.5)`.
    #[inline]
    pub fn em_f32(v: f32) -> Self {
        Self::Em(Fixed::from_f32(v))
    }
}

/// Ergonomic postfix dimension helpers (`1.em()`, `16.px()`, `50.pct()`, `0.5_f32.em()`).
pub trait DimensionExt: Copy {
    fn px(self) -> Dimension;
    fn pct(self) -> Dimension;
    fn em(self) -> Dimension;
}

impl DimensionExt for i32 {
    #[inline]
    fn px(self) -> Dimension {
        Dimension::Px(Fixed::from_int(self))
    }

    #[inline]
    fn pct(self) -> Dimension {
        Dimension::Percent(Fixed::from_int(self))
    }

    #[inline]
    fn em(self) -> Dimension {
        Dimension::Em(Fixed::from_int(self))
    }
}

impl DimensionExt for f32 {
    #[inline]
    fn px(self) -> Dimension {
        Dimension::Px(Fixed::from_f32(self))
    }

    #[inline]
    fn pct(self) -> Dimension {
        Dimension::Percent(Fixed::from_f32(self))
    }

    #[inline]
    fn em(self) -> Dimension {
        Dimension::Em(Fixed::from_f32(self))
    }
}

impl DimensionExt for Fixed {
    #[inline]
    fn px(self) -> Dimension {
        Dimension::Px(self)
    }

    #[inline]
    fn pct(self) -> Dimension {
        Dimension::Percent(self)
    }

    #[inline]
    fn em(self) -> Dimension {
        Dimension::Em(self)
    }
}

#[mirui::native]
impl From<i32> for Dimension {
    #[inline]
    fn from(v: i32) -> Self {
        Self::Px(Fixed::from_int(v))
    }
}

#[mirui::native]
impl From<u16> for Dimension {
    #[inline]
    fn from(v: u16) -> Self {
        Self::Px(v.into())
    }
}

#[mirui::native]
impl From<Fixed> for Dimension {
    #[inline]
    fn from(v: Fixed) -> Self {
        Self::Px(v)
    }
}

impl Dimension {
    /// Whether `op` on the raw values of two lengths of one unit stays in
    /// range; lengths of different units combine to the left one.
    fn fits(self, rhs: Self, op: fn(i32, i32) -> Option<i32>) -> bool {
        match (self, rhs) {
            (Self::Px(a), Self::Px(b))
            | (Self::Percent(a), Self::Percent(b))
            | (Self::Em(a), Self::Em(b)) => op(a.to_bits(), b.to_bits()).is_some(),
            _ => true,
        }
    }
}

#[mirui::native]
impl core::ops::Add for Dimension {
    type Output = Self;
    /// Px + Px = Px, Percent + Percent = Percent, Em + Em = Em.
    #[inline]
    #[native(check = "Dimension::fits(self, rhs, i32::checked_add)", trap = Overflow)]
    fn add(self, rhs: Self) -> Self {
        match (self, rhs) {
            (Self::Px(a), Self::Px(b)) => Self::Px(a + b),
            (Self::Percent(a), Self::Percent(b)) => Self::Percent(a + b),
            (Self::Em(a), Self::Em(b)) => Self::Em(a + b),
            _ => self,
        }
    }
}

#[mirui::native]
impl core::ops::Sub for Dimension {
    type Output = Self;
    #[inline]
    #[native(check = "Dimension::fits(self, rhs, i32::checked_sub)", trap = Overflow)]
    fn sub(self, rhs: Self) -> Self {
        match (self, rhs) {
            (Self::Px(a), Self::Px(b)) => Self::Px(a - b),
            (Self::Percent(a), Self::Percent(b)) => Self::Percent(a - b),
            (Self::Em(a), Self::Em(b)) => Self::Em(a - b),
            _ => self,
        }
    }
}

#[mirui::native]
impl core::ops::Mul<Fixed> for Dimension {
    type Output = Self;
    #[inline]
    fn mul(self, rhs: Fixed) -> Self {
        match self {
            Self::Px(v) => Self::Px(v * rhs),
            Self::Percent(v) => Self::Percent(v * rhs),
            Self::Em(v) => Self::Em(v * rhs),
            other => other,
        }
    }
}

#[mirui::native]
impl core::ops::Div<Fixed> for Dimension {
    type Output = Self;
    #[inline]
    #[native(check = "rhs != Fixed::ZERO", trap = DivideByZero)]
    fn div(self, rhs: Fixed) -> Self {
        match self {
            Self::Px(v) => Self::Px(v / rhs),
            Self::Percent(v) => Self::Percent(v / rhs),
            Self::Em(v) => Self::Em(v / rhs),
            other => other,
        }
    }
}

/// 2D point in `Dimension` space — px / percent / auto. Resolves to a
/// concrete `(Fixed, Fixed)` pair against a parent size at use time.
#[mirui::native]
#[derive(Clone, Copy, Debug, Default)]
pub struct DimPoint {
    pub x: Dimension,
    pub y: Dimension,
}

#[mirui::native]
impl From<crate::types::Point> for DimPoint {
    fn from(p: crate::types::Point) -> Self {
        Self {
            x: Dimension::Px(p.x),
            y: Dimension::Px(p.y),
        }
    }
}

impl<X: Into<Dimension>, Y: Into<Dimension>> From<(X, Y)> for DimPoint {
    fn from((x, y): (X, Y)) -> Self {
        Self {
            x: x.into(),
            y: y.into(),
        }
    }
}

#[mirui::native]
impl DimPoint {
    pub const ZERO: Self = Self {
        x: Dimension::Px(Fixed::ZERO),
        y: Dimension::Px(Fixed::ZERO),
    };

    /// `(50, 50)` percent → centre of any rect.
    pub const CENTER: Self = Self {
        x: Dimension::Percent(Fixed::from_int(50)),
        y: Dimension::Percent(Fixed::from_int(50)),
    };

    pub const fn px(x: i32, y: i32) -> Self {
        Self {
            x: Dimension::px(x),
            y: Dimension::px(y),
        }
    }

    pub const fn percent(x: i32, y: i32) -> Self {
        Self {
            x: Dimension::percent(x),
            y: Dimension::percent(y),
        }
    }

    /// Resolve against a `(parent_w, parent_h)` rect. `Auto` / `Content`
    /// fall back to zero — they're meaningless for a tap target.
    pub fn resolve(self, parent_w: Fixed, parent_h: Fixed) -> (Fixed, Fixed) {
        (
            self.x.resolve_or(parent_w, Fixed::ZERO),
            self.y.resolve_or(parent_h, Fixed::ZERO),
        )
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/dimension.rs"]
mod tests;
