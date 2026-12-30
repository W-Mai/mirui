//! Rounded-display contour geometry (`DisplayContour`).

use crate::types::Fixed;

use super::{DisplayInfo, SafeAreaInsets};

const SAFE_SQ_LIMIT: Fixed = Fixed::from_int(2048);
const SOLVE_LIMIT: Fixed = Fixed::from_int(1024);

#[inline]
fn sqrt_diff(a: Fixed, b: Fixed) -> Fixed {
    if !a.is_positive() || a <= b {
        return Fixed::ZERO;
    }
    let b = b.max(Fixed::ZERO);
    if a <= SAFE_SQ_LIMIT {
        return ((a - b) * (a + b)).sqrt();
    }
    let mut sa = a;
    let mut sb = b;
    let mut scale = 1i32;
    let eps = Fixed::from_ratio(1, 256);
    while sa > SAFE_SQ_LIMIT {
        sa = sa / 2;
        sb = (sb / 2 + eps).min(sa);
        scale *= 2;
    }
    ((sa - sb) * (sa + sb)).sqrt() * scale
}

/// Logical boundary of a rounded-rectangle display (`radius` clamped to `min(width, height) / 2`).
#[mirui::native]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayContour {
    pub width: Fixed,
    pub height: Fixed,
    pub radius: Fixed,
}

#[mirui::native]
impl DisplayContour {
    /// Construct a normalized contour, clamping negative sizes to `0` and `radius` to `min(w, h) / 2`.
    pub fn new(width: Fixed, height: Fixed, radius: Fixed) -> Self {
        let w = width.max(Fixed::ZERO);
        let h = height.max(Fixed::ZERO);
        let max_r = w.min(h) / 2;
        Self {
            width: w,
            height: h,
            radius: radius.clamp(Fixed::ZERO, max_r),
        }
    }

    /// Construct a contour from [`DisplayInfo`] and `screen_radius`.
    #[native(skip)]
    pub fn from_display(info: DisplayInfo, radius: Fixed) -> Self {
        Self::new(
            Fixed::from_int(info.width as i32),
            Fixed::from_int(info.height as i32),
            radius,
        )
    }

    /// Returns `true` when dimensions and corner radius are all positive.
    #[inline]
    pub const fn is_rounded(&self) -> bool {
        self.radius.is_positive() && self.width.is_positive() && self.height.is_positive()
    }

    #[inline]
    fn normalized(&self) -> Self {
        Self::new(self.width, self.height, self.radius)
    }

    /// Maximum-area inscribed rectangular [`SafeAreaInsets`] inside this contour.
    #[native(no_panic = "constant non-zero divisors")]
    pub fn inscribed_safe_area(&self) -> SafeAreaInsets {
        let c = self.normalized();
        if !c.is_rounded() {
            return SafeAreaInsets::ZERO;
        }
        let r = c.radius;
        let lx = c.width - r * 2;
        let ly = c.height - r * 2;

        if lx == ly {
            let mut sr = r;
            let mut scale = 1i32;
            while sr > SAFE_SQ_LIMIT {
                sr = sr / 2;
                scale *= 2;
            }
            let half_diag = (sr * sr / 2).sqrt() * scale;
            return SafeAreaInsets::uniform(r - half_diag);
        }

        let transposed = lx > ly;
        let (mut sa, mut sb) = if transposed { (ly, lx) } else { (lx, ly) };
        let mut rs = r;
        let mut scale = 1i32;
        while sb.max(rs) > SOLVE_LIMIT {
            sa = sa / 2;
            sb = sb / 2;
            rs = rs / 2;
            scale *= 2;
        }

        let step = Fixed::from_ratio(1, 256);
        let mut lo = Fixed::ZERO;
        let mut hi = rs;
        while hi - lo > step {
            let ry = (lo + hi) / 2;
            let rx = sqrt_diff(rs, ry);
            let f = sa * rx - sb * ry + (rx - ry) * (rx + ry) * 2;
            if f.is_zero() {
                lo = ry;
                hi = ry;
                break;
            } else if f.is_positive() {
                lo = ry;
            } else {
                hi = ry;
            }
        }
        let ry = (((lo + hi) / 2) * scale).min(r);
        let rx = sqrt_diff(r, ry);
        let dx = r - rx;
        let dy = r - ry;
        let (ins_x, ins_y) = if transposed { (dy, dx) } else { (dx, dy) };
        SafeAreaInsets {
            top: ins_y,
            right: ins_x,
            bottom: ins_y,
            left: ins_x,
        }
    }

    /// Required horizontal inset so vertical band `[y0, y1]` with corner radius `child_radius`
    /// clears the contour by at least `margin`.
    pub fn horizontal_inset(
        &self,
        y0: Fixed,
        y1: Fixed,
        margin: Fixed,
        child_radius: Fixed,
    ) -> Fixed {
        let g = margin.max(Fixed::ZERO);
        let c = self.normalized();
        if !c.is_rounded() {
            return g;
        }
        let r = c.radius;
        let r_avail = (r - g).max(Fixed::ZERO);
        let eff_rc = child_radius.max(Fixed::ZERO).min(r_avail);
        let top_edge = r - eff_rc;
        let dy_top = if y0 >= top_edge {
            Fixed::ZERO
        } else if y0 <= Fixed::ZERO {
            r
        } else {
            top_edge - y0
        };
        let bot_edge = (c.height - r) + eff_rc;
        let dy_bot = if y1 <= bot_edge {
            Fixed::ZERO
        } else if y1 >= c.height {
            r
        } else {
            y1 - bot_edge
        };
        let dy = dy_top.max(dy_bot);
        if !dy.is_positive() {
            return g;
        }
        let r_eff = r_avail - eff_rc;
        let base = r - eff_rc;
        let inset = if dy >= r_eff {
            base
        } else {
            base - sqrt_diff(r_eff, dy)
        };
        inset.max(g)
    }

    /// Required vertical inset so horizontal band `[x0, x1]` with corner radius `child_radius`
    /// clears the contour by at least `margin`.
    pub fn vertical_inset(
        &self,
        x0: Fixed,
        x1: Fixed,
        margin: Fixed,
        child_radius: Fixed,
    ) -> Fixed {
        let c = self.normalized();
        Self {
            width: c.height,
            height: c.width,
            radius: c.radius,
        }
        .horizontal_inset(x0, x1, margin, child_radius)
    }

    /// Minimum top/bottom offset so a horizontally centered element of `content_width` clears the arcs.
    pub fn cap_inset_y(&self, content_width: Fixed, margin: Fixed) -> Fixed {
        let g = margin.max(Fixed::ZERO);
        let c = self.normalized();
        if !c.is_rounded() {
            return g;
        }
        let r = c.radius;
        let straight_half = (c.width - r * 2) / 2;
        let need_half = content_width.max(Fixed::ZERO) / 2;
        let span = need_half - straight_half;
        if !span.is_positive() {
            return g;
        }
        let r_eff = (r - g).max(Fixed::ZERO);
        let inset = if span >= r_eff {
            r
        } else {
            r - sqrt_diff(r_eff, span)
        };
        inset.max(g)
    }

    /// Minimum left/right offset so a vertically centered element of `content_height` clears the arcs.
    pub fn cap_inset_x(&self, content_height: Fixed, margin: Fixed) -> Fixed {
        let c = self.normalized();
        Self {
            width: c.height,
            height: c.width,
            radius: c.radius,
        }
        .cap_inset_y(content_height, margin)
    }

    /// Usable horizontal chord width at viewport `y`.
    pub fn chord_width(&self, y: Fixed, margin: Fixed) -> Fixed {
        let c = self.normalized();
        let inset = c.horizontal_inset(y, y, margin, Fixed::ZERO);
        let half_w = c.width / 2;
        if inset >= half_w {
            Fixed::ZERO
        } else {
            (half_w - inset) * 2
        }
    }

    /// Usable vertical chord height at viewport `x`.
    pub fn chord_height(&self, x: Fixed, margin: Fixed) -> Fixed {
        let c = self.normalized();
        let inset = c.vertical_inset(x, x, margin, Fixed::ZERO);
        let half_h = c.height / 2;
        if inset >= half_h {
            Fixed::ZERO
        } else {
            (half_h - inset) * 2
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/surface/contour.rs"]
mod tests;
