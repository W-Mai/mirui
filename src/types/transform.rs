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
mod tests {
    use super::*;

    #[test]
    fn identity_passes_point_through() {
        let t = Transform::IDENTITY;
        assert!(t.is_identity());
        assert_eq!(Transform::default(), Transform::IDENTITY);
    }

    #[test]
    fn non_identity_fails_is_identity() {
        let t = Transform::translate(Fixed::from_int(5), Fixed::ZERO);
        assert!(!t.is_identity());
    }

    #[test]
    fn translate_applied_to_point() {
        let t = Transform::translate(Fixed::from_int(3), Fixed::from_int(-2));
        let p = t.apply_point(Point {
            x: Fixed::from_int(10),
            y: Fixed::from_int(10),
        });
        assert_eq!(p.x.to_int(), 13);
        assert_eq!(p.y.to_int(), 8);
    }

    #[test]
    fn scale_applied_to_point() {
        let t = Transform::scale(Fixed::from_int(2), Fixed::from_int(3));
        let p = t.apply_point(Point {
            x: Fixed::from_int(5),
            y: Fixed::from_int(5),
        });
        assert_eq!(p.x.to_int(), 10);
        assert_eq!(p.y.to_int(), 15);
    }

    #[test]
    fn compose_order_is_parent_times_child() {
        let child = Transform::translate(Fixed::from_int(10), Fixed::ZERO);
        let parent = Transform::scale(Fixed::from_int(2), Fixed::from_int(2));
        let combined = parent.compose(&child);
        let p = combined.apply_point(Point {
            x: Fixed::ZERO,
            y: Fixed::ZERO,
        });
        assert_eq!(p.x.to_int(), 20);
        assert_eq!(p.y.to_int(), 0);
    }

    #[test]
    fn rotate_90_maps_x_axis_to_y_axis() {
        let t = Transform::rotate_deg(Fixed::from_int(90));
        let p = t.apply_point(Point {
            x: Fixed::ONE,
            y: Fixed::ZERO,
        });
        // Fixed sin/cos has rounding; allow 1 LSB tolerance.
        assert!(
            p.x.abs() < Fixed::from_ratio(1, 64),
            "x should be ~0, got {}",
            p.x.to_f32()
        );
        assert!(
            (p.y - Fixed::ONE).abs() < Fixed::from_ratio(1, 64),
            "y should be ~1, got {}",
            p.y.to_f32()
        );
    }

    #[test]
    fn rotate_composed_with_inverse_is_identity() {
        let a = Fixed::from_int(30);
        let t = Transform::rotate_deg(a);
        let inv = t.inverse().expect("rotation is always invertible");
        let round = t.compose(&inv);
        let eps = Fixed::from_ratio(5, 128);
        assert!((round.m00 - Fixed::ONE).abs() < eps);
        assert!(round.m01.abs() < eps);
        assert!(round.tx.abs() < eps);
        assert!(round.m10.abs() < eps);
        assert!((round.m11 - Fixed::ONE).abs() < eps);
        assert!(round.ty.abs() < eps);
    }

    #[test]
    fn singular_matrix_inverse_is_none() {
        let t = Transform::scale(Fixed::ZERO, Fixed::ONE);
        assert!(t.inverse().is_none());
    }

    #[test]
    fn rectangular_bounds_match_transformed_corners() {
        let values = [-513, -256, -1, 0, 1, 128, 256, 769].map(|raw| Fixed::from_ratio(raw, 256));
        for sx in values {
            for sy in values {
                for cross in [
                    Fixed::ZERO,
                    Fixed::from_ratio(1, 256),
                    Fixed::from_ratio(-1, 256),
                ] {
                    let transform = Transform {
                        m00: sx,
                        m11: sy,
                        m01: cross,
                        m10: -cross,
                        tx: Fixed::from_ratio(-257, 256),
                        ty: Fixed::from_ratio(139, 256),
                    };
                    for origin in values {
                        for width in values {
                            let rect = Rect::new(origin, -origin, width, -width);
                            assert_eq!(
                                transform.apply_rect_bbox(rect),
                                Rect::bounding_quad(&transform.apply_rect(rect)),
                                "{transform:?}, {rect:?}",
                            );
                        }
                    }
                }
            }
        }
        for origin in [
            Fixed::MIN + Fixed::from_int(2),
            Fixed::MAX - Fixed::from_int(2),
        ] {
            for extent in [-Fixed::ONE, Fixed::ZERO, Fixed::ONE] {
                let rect = Rect::new(origin, origin, extent, extent);
                for offset in [-Fixed::ONE, Fixed::ZERO, Fixed::ONE] {
                    let transform = Transform::translate(offset, -offset);
                    assert_eq!(
                        transform.apply_rect_bbox(rect),
                        Rect::bounding_quad(&transform.apply_rect(rect)),
                    );
                }
            }
        }
        for origin in [Fixed::MIN, Fixed::MAX - Fixed::ONE] {
            let rect = Rect::new(origin, origin, Fixed::ONE, Fixed::ONE);
            assert_eq!(
                Transform::IDENTITY.apply_rect_bbox(rect),
                Rect::bounding_quad(&Transform::IDENTITY.apply_rect(rect)),
            );
        }
    }

    #[test]
    fn apply_rect_bbox_for_45_rotation() {
        let r = Rect::new(-1, -1, 2, 2);
        let t = Transform::rotate_deg(Fixed::from_int(45));
        let bb = t.apply_rect_bbox(r);
        let diag = Fixed::from_f32(2.0_f32.sqrt() * 2.0);
        assert!(
            (bb.w - diag).abs() < Fixed::from_ratio(5, 128),
            "bbox w should be ~{}, got {}",
            diag.to_f32(),
            bb.w.to_f32()
        );
        assert!((bb.h - diag).abs() < Fixed::from_ratio(5, 128));
    }

    #[test]
    fn classify_identity() {
        assert_eq!(Transform::IDENTITY.classify(), TransformClass::Identity);
    }

    #[test]
    fn classify_translate() {
        let t = Transform::translate(Fixed::from_int(5), Fixed::from_int(-3));
        assert_eq!(t.classify(), TransformClass::Translate);
    }

    #[test]
    fn classify_axis_aligned_scale() {
        let t = Transform::scale(Fixed::from_int(2), Fixed::from_int(3));
        assert_eq!(t.classify(), TransformClass::AxisAlignedScale);
    }

    #[test]
    fn classify_near_identity_scale_and_tiny_rotation_do_not_collapse_to_translate() {
        for bits in [253, 254, 255, 257, 258, 259] {
            let s = Fixed::from_bits(bits);
            let t = Transform::translate(Fixed::from_int(125), Fixed::from_int(396))
                .compose(&Transform::scale(s, s))
                .compose(&Transform::translate(
                    Fixed::from_int(-125),
                    Fixed::from_int(-396),
                ));
            assert_eq!(
                t.classify(),
                TransformClass::AxisAlignedScale,
                "near-identity scale bits={bits} must never collapse to Translate"
            );
        }
        let tiny_rot = Transform::rotate_deg(Fixed::from_ratio(1, 2));
        assert_ne!(tiny_rot.classify(), TransformClass::Translate);
    }

    #[test]
    fn classify_rotate_90_family() {
        // 180° has off-diag zero → lands in AxisAlignedScale, not Rotate90.
        for deg in &[90, 180, 270, -90] {
            let t = Transform::rotate_deg(Fixed::from_int(*deg));
            let expected = if deg.rem_euclid(180) == 0 {
                TransformClass::AxisAlignedScale
            } else {
                TransformClass::Rotate90
            };
            assert_eq!(t.classify(), expected, "deg = {}", deg);
        }
    }

    #[test]
    fn classify_general() {
        let t = Transform::rotate_deg(Fixed::from_int(30));
        assert_eq!(t.classify(), TransformClass::General);
    }

    #[test]
    fn raster_scale_uses_the_largest_axis_without_downsampling() {
        assert_eq!(
            Transform::scale(Fixed::from_int(2), Fixed::from_int(3)).raster_scale(),
            Fixed::from_int(3)
        );
        assert_eq!(
            Transform::scale(Fixed::HALF, Fixed::HALF).raster_scale(),
            Fixed::ONE
        );
        let rotated = Transform::rotate_deg(Fixed::from_int(30)).raster_scale();
        assert!((rotated - Fixed::ONE).abs() < Fixed::from_ratio(1, 32));
    }

    #[test]
    fn compose_is_associative() {
        let a = Transform::rotate_deg(Fixed::from_int(20));
        let b = Transform::translate(Fixed::from_int(5), Fixed::from_int(-3));
        let c = Transform::scale(Fixed::from_int(2), Fixed::ONE);
        let ab_c = a.compose(&b).compose(&c);
        let a_bc = a.compose(&b.compose(&c));
        // Allow small Fixed rounding drift.
        let eps = Fixed::from_ratio(5, 128);
        assert!((ab_c.m00 - a_bc.m00).abs() < eps);
        assert!((ab_c.tx - a_bc.tx).abs() < eps);
        assert!((ab_c.ty - a_bc.ty).abs() < eps);
    }

    #[test]
    fn translation_shortcuts_preserve_exact_fixed_point_arithmetic() {
        let step = Fixed::from_ratio(1, 256);
        let reference = |left: Transform, right: Transform| Transform {
            m00: left.m00 * right.m00 + left.m01 * right.m10,
            m01: left.m00 * right.m01 + left.m01 * right.m11,
            tx: left.m00 * right.tx + left.m01 * right.ty + left.tx,
            m10: left.m10 * right.m00 + left.m11 * right.m10,
            m11: left.m10 * right.m01 + left.m11 * right.m11,
            ty: left.m10 * right.tx + left.m11 * right.ty + left.ty,
        };
        for translation in [Point::ZERO, Point::new(step, -step), Point::new(-123, 456)] {
            let exact = Transform::translate(translation.x, translation.y);
            for left in [
                exact,
                Transform {
                    m00: Fixed::ONE - step,
                    ..exact
                },
                Transform { m01: step, ..exact },
                Transform {
                    m10: -step,
                    ..exact
                },
                Transform {
                    m11: Fixed::ONE + step,
                    ..exact
                },
            ] {
                for right in [
                    Transform::IDENTITY,
                    exact,
                    Transform::rotate_deg(37.into()),
                    Transform::scale(Fixed::HALF, Fixed::from_int(-2)),
                    Transform {
                        m01: step,
                        m10: -step,
                        ..exact
                    },
                ] {
                    assert_eq!(left.compose(&right), reference(left, right));
                }
                for point in [
                    Point::ZERO,
                    Point::new(step, -step),
                    Point::new(4096, -4096),
                ] {
                    assert_eq!(
                        left.apply_point(point),
                        Point {
                            x: left.m00 * point.x + left.m01 * point.y + left.tx,
                            y: left.m10 * point.x + left.m11 * point.y + left.ty,
                        }
                    );
                }
            }
        }
        for value in [Fixed::MIN, Fixed::MAX] {
            let point = Point::new(value, value);
            assert_eq!(Transform::IDENTITY.apply_point(point), point);
        }
    }
}
