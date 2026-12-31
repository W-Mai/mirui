//! Shareable synchronized camera handle for one or multiple [`AssetViewport`](crate::AssetViewport)s.

use core::fmt;

use mirui::types::{Fixed, Point, Rect};

use crate::projection::{
    AssetPixelSample, AssetZoom, HIGHLIGHT_PULSE_PERIOD_MS, HighlightPixel, MAX_ZOOM_SCALE,
    MIN_FIT_SCALE, MIN_ZOOM_SCALE, ViewportProjection, default_viewport_padding, exp_clamped_f32,
    mul_div_fixed,
};
use crate::sync::{Gate, Shared};

/// Plain `Copy` snapshot of [`SharedCanvasCamera`] state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasCameraSnapshot {
    pub zoom: AssetZoom,
    pub pan_x: Fixed,
    pub pan_y: Fixed,
    pub effective_scale: Fixed,
    pub highlight: Option<HighlightPixel>,
    pub hovered_pixel: Option<AssetPixelSample>,
    pub revision: u64,
}

impl Default for CanvasCameraSnapshot {
    fn default() -> Self {
        Self {
            zoom: AssetZoom::Fit,
            pan_x: Fixed::ZERO,
            pan_y: Fixed::ZERO,
            effective_scale: Fixed::ONE,
            highlight: None,
            hovered_pixel: None,
            revision: 0,
        }
    }
}

struct CameraInner {
    zoom: AssetZoom,
    pan_x: Fixed,
    pan_y: Fixed,
    effective_scale: Fixed,
    highlight: Option<HighlightPixel>,
    hovered_pixel: Option<AssetPixelSample>,
    revision: u64,
}

impl Default for CameraInner {
    fn default() -> Self {
        Self {
            zoom: AssetZoom::Fit,
            pan_x: Fixed::ZERO,
            pan_y: Fixed::ZERO,
            effective_scale: Fixed::ONE,
            highlight: None,
            hovered_pixel: None,
            revision: 0,
        }
    }
}

impl CameraInner {
    fn bump(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    fn clamp_pan(&mut self, viewport_rect: Rect, content_w: Fixed, content_h: Fixed, scale: Fixed) {
        let vp_w = viewport_rect.w.max(Fixed::ONE);
        let vp_h = viewport_rect.h.max(Fixed::ONE);
        let aw = content_w.max(Fixed::ONE) * scale;
        let ah = content_h.max(Fixed::ONE) * scale;
        let two = Fixed::from_int(2);
        let margin = Fixed::from_int(32);
        let max_x = (vp_w / two + aw / two - margin).max(Fixed::ZERO);
        let max_y = (vp_h / two + ah / two - margin).max(Fixed::ZERO);
        self.pan_x = self.pan_x.clamp(-max_x, max_x);
        self.pan_y = self.pan_y.clamp(-max_y, max_y);
    }
}

/// Shareable camera handle for one or multiple synchronized [`AssetViewport`](crate::AssetViewport)s
/// (for example a 3-column A / Diff / B comparison view).
///
/// Cloning a [`SharedCanvasCamera`] shares the same underlying camera state;
/// mutating pan, zoom, or [`HighlightPixel`] from any viewport or external
/// controller automatically synchronizes every bound viewport on the next frame
/// with zero heap allocations.
#[derive(Clone)]
pub struct SharedCanvasCamera {
    inner: Shared<Gate<CameraInner>>,
}

impl Default for SharedCanvasCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for SharedCanvasCamera {
    fn eq(&self, other: &Self) -> bool {
        self.ptr_eq(other)
    }
}

impl Eq for SharedCanvasCamera {}

impl fmt::Debug for SharedCanvasCamera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let snap = self.snapshot();
        f.debug_struct("SharedCanvasCamera")
            .field("zoom", &snap.zoom)
            .field("pan_x", &snap.pan_x)
            .field("pan_y", &snap.pan_y)
            .field("effective_scale", &snap.effective_scale)
            .field("highlight", &snap.highlight)
            .field("revision", &snap.revision)
            .finish()
    }
}

impl SharedCanvasCamera {
    /// Create a fresh camera initialized to [`AssetZoom::Fit`] with zero pan.
    pub fn new() -> Self {
        Self {
            inner: Shared::new(Gate::new(CameraInner::default())),
        }
    }

    /// Returns `true` when both handles reference the same shared camera state.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Shared::ptr_eq(&self.inner, &other.inner)
    }

    fn read<R>(&self, f: impl FnOnce(&CameraInner) -> R) -> R {
        self.inner
            .with(|inner| f(inner))
            .expect("SharedCanvasCamera borrow is non-reentrant")
    }

    fn write<R>(&self, f: impl FnOnce(&mut CameraInner) -> R) -> R {
        self.inner
            .with(f)
            .expect("SharedCanvasCamera borrow is non-reentrant")
    }

    /// Read a complete `Copy` snapshot of the camera state.
    pub fn snapshot(&self) -> CanvasCameraSnapshot {
        self.read(|c| CanvasCameraSnapshot {
            zoom: c.zoom,
            pan_x: c.pan_x,
            pan_y: c.pan_y,
            effective_scale: c.effective_scale,
            highlight: c.highlight,
            hovered_pixel: c.hovered_pixel,
            revision: c.revision,
        })
    }

    /// Monotonic revision bumped on every mutation.
    #[inline]
    pub fn revision(&self) -> u64 {
        self.read(|c| c.revision)
    }

    #[inline]
    pub fn zoom(&self) -> AssetZoom {
        self.read(|c| c.zoom)
    }

    #[inline]
    pub fn pan(&self) -> (Fixed, Fixed) {
        self.read(|c| (c.pan_x, c.pan_y))
    }

    #[inline]
    pub fn effective_scale(&self) -> Fixed {
        self.read(|c| c.effective_scale)
    }

    #[inline]
    pub fn highlight(&self) -> Option<HighlightPixel> {
        self.read(|c| c.highlight)
    }

    #[inline]
    pub fn hovered_pixel(&self) -> Option<AssetPixelSample> {
        self.read(|c| c.hovered_pixel)
    }

    /// Set the zoom policy. Setting [`AssetZoom::Fit`] resets pan to `(0, 0)`.
    pub fn set_zoom(&self, zoom: AssetZoom) {
        self.write(|c| {
            let clamped = match zoom {
                AssetZoom::Fit => AssetZoom::Fit,
                AssetZoom::Scale(z) => AssetZoom::Scale(z.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE)),
            };
            let (new_pan_x, new_pan_y) = if matches!(clamped, AssetZoom::Fit) {
                (Fixed::ZERO, Fixed::ZERO)
            } else {
                (c.pan_x, c.pan_y)
            };
            if c.zoom != clamped || c.pan_x != new_pan_x || c.pan_y != new_pan_y {
                c.zoom = clamped;
                c.pan_x = new_pan_x;
                c.pan_y = new_pan_y;
                if let AssetZoom::Scale(z) = clamped {
                    c.effective_scale = z;
                }
                c.bump();
            }
        });
    }

    /// Directly set pan offsets in logical pixels.
    pub fn set_pan(&self, pan_x: Fixed, pan_y: Fixed) {
        self.write(|c| {
            if c.pan_x != pan_x || c.pan_y != pan_y {
                c.pan_x = pan_x;
                c.pan_y = pan_y;
                c.bump();
            }
        });
    }

    /// Reset to [`AssetZoom::Fit`] and `(0, 0)` pan.
    pub fn reset(&self) {
        self.write(|c| {
            if c.zoom != AssetZoom::Fit || c.pan_x != Fixed::ZERO || c.pan_y != Fixed::ZERO {
                c.zoom = AssetZoom::Fit;
                c.pan_x = Fixed::ZERO;
                c.pan_y = Fixed::ZERO;
                c.bump();
            }
        });
    }

    /// Toggle between [`AssetZoom::Fit`] and `1:1` native scale, resetting pan.
    pub fn toggle_fit_actual(&self) {
        self.write(|c| {
            c.zoom = match c.zoom {
                AssetZoom::Fit => AssetZoom::ACTUAL,
                AssetZoom::Scale(_) => AssetZoom::Fit,
            };
            c.pan_x = Fixed::ZERO;
            c.pan_y = Fixed::ZERO;
            if let AssetZoom::Scale(z) = c.zoom {
                c.effective_scale = z;
            }
            c.bump();
        });
    }

    /// Step zoom up along [`ZOOM_STEPS`](crate::ZOOM_STEPS).
    pub fn zoom_in(&self) {
        self.write(|c| {
            let next = c.zoom.zoom_in(c.effective_scale);
            if c.zoom != next {
                c.zoom = next;
                if let AssetZoom::Scale(z) = next {
                    c.effective_scale = z;
                }
                c.bump();
            }
        });
    }

    /// Step zoom down along [`ZOOM_STEPS`](crate::ZOOM_STEPS).
    pub fn zoom_out(&self) {
        self.write(|c| {
            let prev = c.zoom.zoom_out(c.effective_scale);
            if c.zoom != prev {
                c.zoom = prev;
                if let AssetZoom::Scale(z) = prev {
                    c.effective_scale = z;
                }
                c.bump();
            }
        });
    }

    /// Record the most recently computed effective scale (e.g. from `Fit` layout).
    pub fn record_effective_scale(&self, scale: Fixed) {
        self.write(|c| {
            if scale > Fixed::ZERO {
                c.effective_scale = scale;
            }
        });
    }

    /// Compute the [`ViewportProjection`] for `viewport_rect` and `content_w × content_h`,
    /// recording the resolved `effective_scale`.
    pub fn projection(
        &self,
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
    ) -> ViewportProjection {
        let pad = default_viewport_padding(viewport_rect);
        self.projection_padded(viewport_rect, content_w, content_h, pad)
    }

    /// Compute the [`ViewportProjection`] with an explicit margin `pad`.
    pub fn projection_padded(
        &self,
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        pad: Fixed,
    ) -> ViewportProjection {
        self.write(|c| {
            let proj = ViewportProjection::compute_padded(
                viewport_rect,
                content_w,
                content_h,
                pad,
                c.zoom,
                c.pan_x,
                c.pan_y,
            );
            c.effective_scale = proj.scale;
            proj
        })
    }

    /// Pan the camera by `(dx, dy)` logical pixels, promoting [`AssetZoom::Fit`]
    /// to its resolved [`AssetZoom::Scale`] and clamping against viewport bounds.
    pub fn pan_by(
        &self,
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        dx: Fixed,
        dy: Fixed,
    ) {
        if dx == Fixed::ZERO && dy == Fixed::ZERO {
            return;
        }
        if viewport_rect.w <= Fixed::ZERO || viewport_rect.h <= Fixed::ZERO {
            return;
        }
        self.write(|c| {
            let proj = ViewportProjection::compute(
                viewport_rect,
                content_w,
                content_h,
                c.zoom,
                c.pan_x,
                c.pan_y,
            );
            let scale = proj.scale.max(MIN_ZOOM_SCALE);
            if matches!(c.zoom, AssetZoom::Fit) {
                c.zoom = AssetZoom::Scale(scale);
            }
            c.effective_scale = scale;
            c.pan_x += dx;
            c.pan_y += dy;
            c.clamp_pan(viewport_rect, content_w, content_h, scale);
            c.bump();
        });
    }

    /// Zoom to `target_scale` while keeping the source pixel under viewport-local
    /// `local_anchor` stationary within 1px.
    pub fn zoom_at(
        &self,
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        local_anchor: Point,
        target_scale: Fixed,
    ) -> bool {
        if viewport_rect.w <= Fixed::ZERO || viewport_rect.h <= Fixed::ZERO {
            return false;
        }
        let new_scale = target_scale.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE);
        self.write(|c| {
            let proj = ViewportProjection::compute(
                viewport_rect,
                content_w,
                content_h,
                c.zoom,
                c.pan_x,
                c.pan_y,
            );
            let old_scale = proj.scale.max(MIN_FIT_SCALE);
            if new_scale == old_scale {
                return false;
            }
            let two = Fixed::from_int(2);
            let cx = viewport_rect.w / two;
            let cy = viewport_rect.h / two;
            let off_x = local_anchor.x - cx;
            let off_y = local_anchor.y - cy;
            c.pan_x = off_x - mul_div_fixed(off_x - c.pan_x, new_scale, old_scale);
            c.pan_y = off_y - mul_div_fixed(off_y - c.pan_y, new_scale, old_scale);
            c.zoom = AssetZoom::Scale(new_scale);
            c.effective_scale = new_scale;
            c.clamp_pan(viewport_rect, content_w, content_h, new_scale);
            c.bump();
            true
        })
    }

    /// Apply continuous pinch magnification (`exp(delta)`) anchored at `local_anchor`.
    pub fn magnify_at(
        &self,
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        local_anchor: Point,
        delta: Fixed,
    ) -> bool {
        let d = delta.to_f32();
        if !d.is_finite() || d.abs() < 1e-4 {
            return false;
        }
        if viewport_rect.w <= Fixed::ZERO || viewport_rect.h <= Fixed::ZERO {
            return false;
        }
        let old_scale = self.projection(viewport_rect, content_w, content_h).scale;
        let factor = exp_clamped_f32(d);
        let target = Fixed::from_f32(old_scale.max(MIN_FIT_SCALE).to_f32() * factor);
        self.zoom_at(viewport_rect, content_w, content_h, local_anchor, target)
    }

    /// Apply scroll-wheel zoom anchored at `local_anchor` (positive `wheel_dy` zooms in).
    pub fn wheel_zoom_at(
        &self,
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        local_anchor: Point,
        wheel_dy: Fixed,
    ) -> bool {
        let dy = wheel_dy.to_f32();
        if !dy.is_finite() || dy.abs() < 0.01 {
            return false;
        }
        let delta = Fixed::from_f32((dy * 0.0085).clamp(-1.0, 1.0));
        self.magnify_at(viewport_rect, content_w, content_h, local_anchor, delta)
    }

    /// Center the camera on source pixel `(x, y)` and activate a pulsing
    /// [`HighlightPixel`] reticle starting at `now_ms`.
    pub fn focus_pixel(&self, x: u16, y: u16, content_size: (u16, u16), now_ms: u32) -> bool {
        self.focus_pixel_with_min_scale(x, y, content_size, Fixed::ZERO, now_ms)
    }

    /// Center the camera on source pixel `(x, y)`, optionally zooming in to at
    /// least `min_scale`, and activate a pulsing [`HighlightPixel`] reticle.
    pub fn focus_pixel_with_min_scale(
        &self,
        x: u16,
        y: u16,
        content_size: (u16, u16),
        min_scale: Fixed,
        now_ms: u32,
    ) -> bool {
        let (w, h) = content_size;
        if w == 0 || h == 0 {
            return false;
        }
        let cx = x.min(w - 1);
        let cy = y.min(h - 1);
        self.write(|c| {
            let base_scale = match c.zoom {
                AssetZoom::Scale(s) => s,
                AssetZoom::Fit => c.effective_scale.max(Fixed::ONE),
            };
            let target_scale = if min_scale > base_scale {
                min_scale.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE)
            } else {
                base_scale.clamp(MIN_FIT_SCALE, MAX_ZOOM_SCALE)
            };
            if min_scale > Fixed::ZERO || matches!(c.zoom, AssetZoom::Fit) {
                c.zoom = AssetZoom::Scale(target_scale.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE));
            }
            c.effective_scale = target_scale;
            let two = Fixed::from_int(2);
            let du = (Fixed::from_int(i32::from(cx)) + Fixed::HALF)
                - Fixed::from_int(i32::from(w)) / two;
            let dv = (Fixed::from_int(i32::from(cy)) + Fixed::HALF)
                - Fixed::from_int(i32::from(h)) / two;
            c.pan_x = -(du * target_scale);
            c.pan_y = -(dv * target_scale);
            let prev_color = c.highlight.and_then(|h| h.color);
            let prev_period = c
                .highlight
                .map_or(HIGHLIGHT_PULSE_PERIOD_MS, |h| h.pulse_period_ms);
            c.highlight = Some(HighlightPixel {
                x: cx,
                y: cy,
                started_ms: now_ms,
                pulse_period_ms: prev_period,
                color: prev_color,
            });
            c.bump();
            true
        })
    }

    /// Replace or clear the highlighted pixel reticle.
    pub fn set_highlight(&self, highlight: Option<HighlightPixel>) {
        self.write(|c| {
            if c.highlight != highlight {
                c.highlight = highlight;
                c.bump();
            }
        });
    }

    /// Clear any active pixel highlight reticle.
    pub fn clear_highlight(&self) {
        self.set_highlight(None);
    }

    /// Update the shared hovered pixel sample.
    pub fn set_hovered_pixel(&self, sample: Option<AssetPixelSample>) {
        self.write(|c| {
            if c.hovered_pixel != sample {
                c.hovered_pixel = sample;
                c.bump();
            }
        });
    }
}
