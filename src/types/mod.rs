pub mod dimension;
pub mod fixed;
mod grid_basis;
mod physical_rect;
pub mod transform;
pub mod transform_3d;
pub mod viewport;
mod wire_mirror;

pub(crate) use wire_mirror::wire_mirror;

pub use dimension::{DimPoint, Dimension, DimensionExt};
pub use fixed::{Fixed, Fixed64};
pub use grid_basis::GridBasis;
pub use physical_rect::PhysicalRect;
pub use transform::{Transform, TransformClass};
pub use transform_3d::Transform3D;
pub use viewport::Viewport;

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: Fixed,
    pub y: Fixed,
}

#[mirui::native]
impl Point {
    pub const ZERO: Self = Self {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
    };

    pub fn new(x: impl Into<Fixed>, y: impl Into<Fixed>) -> Self {
        Self {
            x: x.into(),
            y: y.into(),
        }
    }

    pub fn floor(&self) -> (i32, i32) {
        (self.x.to_int(), self.y.to_int())
    }

    pub fn ceil(&self) -> (i32, i32) {
        (self.x.ceil().to_int(), self.y.ceil().to_int())
    }

    pub fn round(&self) -> (i32, i32) {
        (self.x.round().to_int(), self.y.round().to_int())
    }
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: Fixed,
    pub y: Fixed,
    pub w: Fixed,
    pub h: Fixed,
}

#[mirui::native]
impl Rect {
    pub const ZERO: Self = Self {
        x: Fixed::ZERO,
        y: Fixed::ZERO,
        w: Fixed::ZERO,
        h: Fixed::ZERO,
    };

    pub fn intersect(&self, other: &Rect) -> Option<Rect> {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = (self.x + self.w).min(other.x + other.w);
        let y2 = (self.y + self.h).min(other.y + other.h);
        if x1 < x2 && y1 < y2 {
            Some(Rect {
                x: x1,
                y: y1,
                w: x2 - x1,
                h: y2 - y1,
            })
        } else {
            None
        }
    }

    pub fn inflate(&self, amount: Fixed) -> Rect {
        Rect {
            x: self.x - amount,
            y: self.y - amount,
            w: self.w + amount * Fixed::from_int(2),
            h: self.h + amount * Fixed::from_int(2),
        }
    }

    #[native(no_panic = "constant indices into a four-point array")]
    pub fn bounding_quad(q: &[Point; 4]) -> Rect {
        let mut min_x = q[0].x;
        let mut max_x = q[0].x;
        let mut min_y = q[0].y;
        let mut max_y = q[0].y;
        for p in &q[1..] {
            if p.x < min_x {
                min_x = p.x;
            }
            if p.x > max_x {
                max_x = p.x;
            }
            if p.y < min_y {
                min_y = p.y;
            }
            if p.y > max_y {
                max_y = p.y;
            }
        }
        Self {
            x: min_x,
            y: min_y,
            w: max_x - min_x,
            h: max_y - min_y,
        }
    }

    pub fn union(&self, other: &Rect) -> Rect {
        let ax1 = self.x + self.w;
        let ay1 = self.y + self.h;
        let bx1 = other.x + other.w;
        let by1 = other.y + other.h;
        let x0 = if self.x < other.x { self.x } else { other.x };
        let y0 = if self.y < other.y { self.y } else { other.y };
        let x1 = if ax1 > bx1 { ax1 } else { bx1 };
        let y1 = if ay1 > by1 { ay1 } else { by1 };
        Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        }
    }

    #[inline(always)]
    pub fn is_aligned(&self) -> bool {
        self.x.is_integer() && self.y.is_integer() && self.w.is_integer() && self.h.is_integer()
    }

    /// Pixel bounds: (x0, y0, x1, y1) — floor for top-left, ceil for bottom-right
    #[inline(always)]
    pub fn pixel_bounds(&self) -> (i32, i32, i32, i32) {
        (
            self.x.to_int(),
            self.y.to_int(),
            (self.x + self.w).ceil().to_int(),
            (self.y + self.h).ceil().to_int(),
        )
    }

    /// Construct from integer values
    #[inline(always)]
    pub fn new(
        x: impl Into<Fixed>,
        y: impl Into<Fixed>,
        w: impl Into<Fixed>,
        h: impl Into<Fixed>,
    ) -> Self {
        Self {
            x: x.into(),
            y: y.into(),
            w: w.into(),
            h: h.into(),
        }
    }
}

impl Rect {
    /// Inset all four sides by `inset.max(0)`, clamping width and height to `>= 0`.
    #[inline]
    pub fn inset_uniform(self, inset: Fixed) -> Self {
        let d = inset.max(Fixed::ZERO);
        let d2 = d * Fixed::from_int(2);
        Self {
            x: self.x + d,
            y: self.y + d,
            w: (self.w - d2).max(Fixed::ZERO),
            h: (self.h - d2).max(Fixed::ZERO),
        }
    }
}

#[mirui::native(packed)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

#[mirui::native]
impl Color {
    #[inline(always)]
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    #[inline(always)]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b, a: 255 }
    }

    pub fn blend_with(self, other: Color, t: Fixed) -> Color {
        Color::lerp(self, other, t)
    }

    pub fn scale_alpha(self, factor: u8) -> Color {
        Color {
            r: self.r,
            g: self.g,
            b: self.b,
            a: ((self.a as u16 * factor as u16 + 127) / 255) as u8,
        }
    }

    /// Linear interpolation in 8-bit channel space. `t` is clamped to
    /// [0, 1]; t=0 returns `a`, t=1 returns `b`.
    pub fn lerp(a: Color, b: Color, t: Fixed) -> Color {
        // Q24.8 weights give exact byte products bounded by 255 * 256.
        let weight = (t.clamp(Fixed::ZERO, Fixed::ONE) * Fixed::from_int(256)).to_int() as u32;
        let mix = |ca: u8, cb: u8| -> u8 {
            ((u32::from(ca) * (256 - weight) + u32::from(cb) * weight) >> 8) as u8
        };
        Color {
            r: mix(a.r, b.r),
            g: mix(a.g, b.g),
            b: mix(a.b, b.b),
            a: mix(a.a, b.a),
        }
    }
}

/// 0 = fully transparent, 255 = fully opaque.
#[mirui::native]
pub type Opa = u8;

#[derive(Clone, Copy, Debug)]
pub struct NormColor {
    pub r: Fixed,
    pub g: Fixed,
    pub b: Fixed,
    pub a: Fixed,
}

const F255: Fixed = Fixed::from_int(255);

impl From<Color> for NormColor {
    fn from(c: Color) -> Self {
        Self {
            r: Fixed::from_int(c.r as i32) / F255,
            g: Fixed::from_int(c.g as i32) / F255,
            b: Fixed::from_int(c.b as i32) / F255,
            a: Fixed::from_int(c.a as i32) / F255,
        }
    }
}

impl From<NormColor> for Color {
    fn from(nc: NormColor) -> Self {
        Self {
            r: nc.r.map01(F255).to_int() as u8,
            g: nc.g.map01(F255).to_int() as u8,
            b: nc.b.map01(F255).to_int() as u8,
            a: nc.a.map01(F255).to_int() as u8,
        }
    }
}

impl Color {
    pub fn normalized(&self) -> NormColor {
        NormColor::from(*self)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/color_tests.rs"]
mod color_tests;
