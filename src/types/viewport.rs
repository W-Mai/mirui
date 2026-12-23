use super::{Fixed, PhysicalRect, Point, Rect, Transform};

/// Mapping from a widget's logical coordinate space to the physical
/// pixels of the backing surface — DPI scale today, with rotation and
/// sub-region projection reserved for future extension.
///
/// `scale = 1` means 1 logical pixel == 1 physical pixel; `scale = 2` is
/// a typical HiDPI desktop ratio. Widget-level 2D affine transforms are
/// a separate concern — see [`super::Transform`].
#[mirui::native]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    physical_w: u16,
    physical_h: u16,
    logical_w: u16,
    logical_h: u16,
    scale: Fixed,
}

#[inline]
fn inferred_logical_axis(physical: u16, scale: Fixed) -> u16 {
    if scale == Fixed::ONE {
        return physical;
    }
    (Fixed::from(physical) / scale)
        .to_int()
        .clamp(0, i32::from(u16::MAX)) as u16
}

impl Viewport {
    /// Construct. `scale <= 0` is normalized to 1 so downstream consumers
    /// never have to guard against a zero scale.
    #[inline]
    pub fn new(physical_w: u16, physical_h: u16, scale: Fixed) -> Self {
        let scale = if scale <= Fixed::ZERO {
            Fixed::ONE
        } else {
            scale
        };
        Self {
            physical_w,
            physical_h,
            logical_w: inferred_logical_axis(physical_w, scale),
            logical_h: inferred_logical_axis(physical_h, scale),
            scale,
        }
    }

    /// Keep the backend's authoritative logical size when physical pixels
    /// and a quantized scale cannot reconstruct it exactly.
    #[inline]
    pub fn with_logical_size(mut self, width: u16, height: u16) -> Self {
        self.logical_w = width;
        self.logical_h = height;
        self
    }

    #[inline]
    pub fn scale(&self) -> Fixed {
        self.scale
    }

    #[inline]
    pub fn physical_size(&self) -> (u16, u16) {
        (self.physical_w, self.physical_h)
    }

    #[inline]
    pub fn logical_size(&self) -> (u16, u16) {
        (self.logical_w, self.logical_h)
    }

    #[inline]
    pub fn point_to_physical(&self, p: Point) -> Point {
        if self.scale == Fixed::ONE {
            return p;
        }
        Point {
            x: p.x * self.scale,
            y: p.y * self.scale,
        }
    }

    #[inline]
    pub fn rect_to_physical(&self, r: Rect) -> Rect {
        if self.scale == Fixed::ONE {
            return r;
        }
        Rect {
            x: r.x * self.scale,
            y: r.y * self.scale,
            w: r.w * self.scale,
            h: r.h * self.scale,
        }
    }

    /// Convert a logical-pixel Rect to an integer physical-pixel bound
    /// `(x0, y0, x1, y1)`. Top-left floors, bottom-right ceils so the
    /// returned region fully contains the source.
    #[inline]
    pub fn rect_to_physical_pixel_bounds(&self, r: Rect) -> (i32, i32, i32, i32) {
        if self.scale == Fixed::ONE {
            return r.pixel_bounds();
        }
        let x0 = (r.x * self.scale).to_int();
        let y0 = (r.y * self.scale).to_int();
        let x1 = ((r.x + r.w) * self.scale).ceil().to_int();
        let y1 = ((r.y + r.h) * self.scale).ceil().to_int();
        (x0, y0, x1, y1)
    }

    pub fn physical_rect(&self, logical: Rect) -> Option<PhysicalRect> {
        let (width, height) = self.physical_size();
        self.physical_rect_in(logical, u32::from(width), u32::from(height))
    }

    pub(crate) fn logical_cover(&self, physical: PhysicalRect) -> Rect {
        if physical.is_empty() {
            return Rect::ZERO;
        }
        if self.scale == Fixed::ONE {
            return Rect::new(
                physical.x(),
                physical.y(),
                physical.width(),
                physical.height(),
            );
        }
        let upper = |edge| {
            let edge = Fixed::from(edge);
            let value = (edge / self.scale).ceil();
            if value * self.scale < edge {
                value + Fixed::ONE
            } else {
                value
            }
        };
        let left = (Fixed::from(physical.x()) / self.scale).floor();
        let top = (Fixed::from(physical.y()) / self.scale).floor();
        Rect::new(
            left,
            top,
            upper(physical.right()) - left,
            upper(physical.bottom()) - top,
        )
    }

    pub(crate) fn physical_rect_in(
        &self,
        logical: Rect,
        target_width: u32,
        target_height: u32,
    ) -> Option<PhysicalRect> {
        if logical.w <= Fixed::ZERO || logical.h <= Fixed::ZERO {
            return None;
        }
        let (x0, y0, x1, y1) = self.rect_to_physical_pixel_bounds(logical);
        let width = target_width.min(u32::from(self.physical_w)) as i32;
        let height = target_height.min(u32::from(self.physical_h)) as i32;
        let left = x0.clamp(0, width);
        let top = y0.clamp(0, height);
        let right = x1.clamp(0, width);
        let bottom = y1.clamp(0, height);
        if right <= left || bottom <= top {
            return None;
        }
        PhysicalRect::new(
            u16::try_from(left).ok()?,
            u16::try_from(top).ok()?,
            u16::try_from(right - left).ok()?,
            u16::try_from(bottom - top).ok()?,
        )
    }

    #[inline]
    pub fn point_to_logical(&self, p: Point) -> Point {
        if self.scale == Fixed::ONE {
            return p;
        }
        Point {
            x: p.x / self.scale,
            y: p.y / self.scale,
        }
    }

    #[inline]
    pub fn as_transform(&self) -> Transform {
        Transform::scale(self.scale, self.scale)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/types/viewport.rs"]
mod tests;

#[cfg(kani)]
#[path = "../../proofs/kani/types/viewport.rs"]
mod kani_proofs;
