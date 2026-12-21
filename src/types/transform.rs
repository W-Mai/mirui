use super::{Fixed, Point, Rect};

/// 2D affine. Paint-only; layout ignores it.
///
/// ```text
/// [m00  m01  tx ]
/// [m10  m11  ty ]
/// [  0    0   1 ]
/// ```
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transform {
    pub m00: Fixed,
    pub m01: Fixed,
    pub tx: Fixed,
    pub m10: Fixed,
    pub m11: Fixed,
    pub ty: Fixed,
}

#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransformClass {
    Identity,
    Translate,
    AxisAlignedScale,
    Rotate90,
    General,
}

#[mirui::native]
impl Transform {
    pub const IDENTITY: Self = Self {
        m00: Fixed::ONE,
        m01: Fixed::ZERO,
        tx: Fixed::ZERO,
        m10: Fixed::ZERO,
        m11: Fixed::ONE,
        ty: Fixed::ZERO,
    };

    #[inline]
    pub const fn translate(tx: Fixed, ty: Fixed) -> Self {
        Self {
            m00: Fixed::ONE,
            m01: Fixed::ZERO,
            tx,
            m10: Fixed::ZERO,
            m11: Fixed::ONE,
            ty,
        }
    }

    #[inline]
    pub const fn scale(sx: Fixed, sy: Fixed) -> Self {
        Self {
            m00: sx,
            m01: Fixed::ZERO,
            tx: Fixed::ZERO,
            m10: Fixed::ZERO,
            m11: sy,
            ty: Fixed::ZERO,
        }
    }

    #[inline]
    pub fn rotate_deg(angle: Fixed) -> Self {
        let c = Fixed::cos_deg(angle);
        let s = Fixed::sin_deg(angle);
        Self {
            m00: c,
            m01: Fixed::ZERO - s,
            tx: Fixed::ZERO,
            m10: s,
            m11: c,
            ty: Fixed::ZERO,
        }
    }

    /// Blows up at ±90° — caller's problem.
    #[inline]
    #[native(check = "Fixed::cos_deg(sx_deg) != Fixed::ZERO && Fixed::cos_deg(sy_deg) != Fixed::ZERO", trap = DivideByZero)]
    pub fn skew_deg(sx_deg: Fixed, sy_deg: Fixed) -> Self {
        let tan_x = Fixed::sin_deg(sx_deg) / Fixed::cos_deg(sx_deg);
        let tan_y = Fixed::sin_deg(sy_deg) / Fixed::cos_deg(sy_deg);
        Self {
            m00: Fixed::ONE,
            m01: tan_x,
            tx: Fixed::ZERO,
            m10: tan_y,
            m11: Fixed::ONE,
            ty: Fixed::ZERO,
        }
    }

    #[inline]
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// `self × other` — applying the result equals applying `other`
    /// first then `self`. Parent × child convention.
    #[inline]
    pub fn compose(&self, other: &Self) -> Self {
        if self.is_translation() {
            return Self {
                tx: other.tx + self.tx,
                ty: other.ty + self.ty,
                ..*other
            };
        }
        Self {
            m00: self.m00 * other.m00 + self.m01 * other.m10,
            m01: self.m00 * other.m01 + self.m01 * other.m11,
            tx: self.m00 * other.tx + self.m01 * other.ty + self.tx,
            m10: self.m10 * other.m00 + self.m11 * other.m10,
            m11: self.m10 * other.m01 + self.m11 * other.m11,
            ty: self.m10 * other.tx + self.m11 * other.ty + self.ty,
        }
    }

    #[inline]
    pub fn apply_point(&self, p: Point) -> Point {
        if self.is_translation() {
            return Point {
                x: p.x + self.tx,
                y: p.y + self.ty,
            };
        }
        Point {
            x: self.m00 * p.x + self.m01 * p.y + self.tx,
            y: self.m10 * p.x + self.m11 * p.y + self.ty,
        }
    }

    #[inline]
    fn is_translation(&self) -> bool {
        // Arithmetic shortcuts require exact coefficients, not classify's tolerance.
        self.m00 == Fixed::ONE
            && self.m11 == Fixed::ONE
            && self.m01 == Fixed::ZERO
            && self.m10 == Fixed::ZERO
    }

    pub fn apply_rect_bbox(&self, r: Rect) -> Rect {
        if self.m01 == Fixed::ZERO && self.m10 == Fixed::ZERO {
            let (x0, x1) = if self.m00 == Fixed::ONE {
                (r.x + self.tx, (r.x + r.w) + self.tx)
            } else {
                (self.m00 * r.x + self.tx, self.m00 * (r.x + r.w) + self.tx)
            };
            let (y0, y1) = if self.m11 == Fixed::ONE {
                (r.y + self.ty, (r.y + r.h) + self.ty)
            } else {
                (self.m11 * r.y + self.ty, self.m11 * (r.y + r.h) + self.ty)
            };
            return Rect {
                x: x0.min(x1),
                y: y0.min(y1),
                w: x0.max(x1) - x0.min(x1),
                h: y0.max(y1) - y0.min(y1),
            };
        }
        Rect::bounding_quad(&self.apply_rect(r))
    }

    pub fn apply_rect(&self, r: Rect) -> [Point; 4] {
        let x0 = r.x;
        let y0 = r.y;
        let x1 = r.x + r.w;
        let y1 = r.y + r.h;
        [
            self.apply_point(Point { x: x0, y: y0 }),
            self.apply_point(Point { x: x1, y: y0 }),
            self.apply_point(Point { x: x1, y: y1 }),
            self.apply_point(Point { x: x0, y: y1 }),
        ]
    }

    pub(crate) fn raster_scale(&self) -> Fixed {
        let x = (self.m00 * self.m00 + self.m10 * self.m10).sqrt();
        let y = (self.m01 * self.m01 + self.m11 * self.m11).sqrt();
        x.max(y).max(Fixed::ONE)
    }

    #[inline]
    pub fn determinant(&self) -> Fixed {
        self.m00 * self.m11 - self.m01 * self.m10
    }

    /// `None` on singular (determinant == 0).
    #[native(no_panic = "a zero determinant returns None before the division")]
    pub fn inverse(&self) -> Option<Self> {
        let det = self.determinant();
        if det == Fixed::ZERO {
            return None;
        }
        let inv_det = Fixed::ONE / det;
        Some(Self {
            m00: self.m11 * inv_det,
            m01: (Fixed::ZERO - self.m01) * inv_det,
            tx: (self.m01 * self.ty - self.m11 * self.tx) * inv_det,
            m10: (Fixed::ZERO - self.m10) * inv_det,
            m11: self.m00 * inv_det,
            ty: (self.m10 * self.tx - self.m00 * self.ty) * inv_det,
        })
    }

    /// Epsilon-tolerant for `AxisAlignedScale` / `Rotate90` so `rotate_deg(90)`
    /// lands in `Rotate90` instead of `General` (Q24.8 cos/sin rounding drifts
    /// by ~1 LSB).
    ///
    /// `Identity` and `Translate` are exact: backends drop `m00..m11` on those
    /// classes, and dropping even a 1-LSB scale error around an origin shifts
    /// widgets by several pixels away from their `PaintedCoverage`.
    pub fn classify(&self) -> TransformClass {
        if self.is_identity() {
            return TransformClass::Identity;
        }
        if self.is_translation() {
            return TransformClass::Translate;
        }

        let eps = Fixed::from_ratio(1, 64);
        let near_zero = |v: Fixed| v.abs() < eps;
        let near_one = |v: Fixed| (v - Fixed::ONE).abs() < eps;
        let near_neg_one = |v: Fixed| (v + Fixed::ONE).abs() < eps;

        let scale_like = near_zero(self.m01) && near_zero(self.m10);
        if scale_like {
            return TransformClass::AxisAlignedScale;
        }

        let diag_zero = near_zero(self.m00) && near_zero(self.m11);
        if diag_zero
            && ((near_one(self.m01) && near_neg_one(self.m10))
                || (near_neg_one(self.m01) && near_one(self.m10)))
        {
            return TransformClass::Rotate90;
        }

        TransformClass::General
    }
}

#[mirui::native]
impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/transform.rs"]
mod tests;
