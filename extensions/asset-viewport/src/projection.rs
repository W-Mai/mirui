//! Pure-`Fixed` coordinate projection, zoom step ladder, pixel sampling,
//! highlight pulse math, and loupe geometry.

use alloc::string::String;
use core::fmt::{self, Write as _};

use mirui::render::texture::Texture;
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::theme::ThemedColor;

use crate::layers::{SPRITE_HALO_BOTTOM, SPRITE_HALO_LEFT, SPRITE_HALO_RIGHT, SPRITE_HALO_TOP};

/// Minimum explicit zoom factor (`0.25×`).
pub const MIN_ZOOM_SCALE: Fixed = Fixed::from_ratio(1, 4);
/// Minimum automatic `Fit` scale factor (`~0.10×`).
pub const MIN_FIT_SCALE: Fixed = Fixed::from_ratio(1, 10);
/// Maximum zoom factor (`32×`).
pub const MAX_ZOOM_SCALE: Fixed = Fixed::from_int(32);

/// Minimum effective scale at which the `>= 4×` source-pixel grid renders.
pub const PIXEL_GRID_MIN_SCALE: Fixed = Fixed::from_int(4);
/// Minimum effective scale at which the hover pixel outline & 1:1 corner loupe appear.
pub const HOVER_OUTLINE_MIN_SCALE: Fixed = Fixed::from_int(3);

/// Maximum elapsed time between two primary clicks to trigger a double-click reset.
pub const DOUBLE_CLICK_WINDOW_MS: u32 = 320;
/// Maximum pointer drift between two clicks to qualify as a double-click.
pub const DOUBLE_CLICK_MAX_DELTA: Fixed = Fixed::from_int(6);
/// Default pulse cycle duration in milliseconds for [`HighlightPixel`].
pub const HIGHLIGHT_PULSE_PERIOD_MS: u32 = 1200;

/// Discrete step ladder used by [`AssetZoom::zoom_in`] and [`AssetZoom::zoom_out`].
pub const ZOOM_STEPS: &[Fixed] = &[
    Fixed::from_ratio(1, 4),
    Fixed::from_ratio(1, 2),
    Fixed::from_int(1),
    Fixed::from_int(2),
    Fixed::from_int(3),
    Fixed::from_int(4),
    Fixed::from_int(6),
    Fixed::from_int(8),
    Fixed::from_int(12),
    Fixed::from_int(16),
    Fixed::from_int(24),
    Fixed::from_int(32),
];

/// Exact `(a * b) / denom` in Q24.8 using `i64` intermediates to avoid overflow
/// and intermediate truncation.
#[inline]
pub(crate) fn mul_div_fixed(a: Fixed, b: Fixed, denom: Fixed) -> Fixed {
    let den = i64::from(denom.to_bits());
    if den == 0 {
        return Fixed::ZERO;
    }
    let num = i64::from(a.to_bits()) * i64::from(b.to_bits());
    Fixed::from_bits((num / den).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32)
}

/// Pure-`core` `[3/3]` Padé approximant to `exp(delta)` on `[-1, 1]`
/// (max relative error `< 3e-5`, zero `std` / `libm` dependencies).
#[inline]
pub(crate) fn exp_clamped_f32(delta: f32) -> f32 {
    let x = delta.clamp(-1.0, 1.0);
    let x2 = x * x;
    let x3 = x2 * x;
    let num = 1.0 + 0.5 * x + 0.1 * x2 + (1.0 / 120.0) * x3;
    let den = 1.0 - 0.5 * x + 0.1 * x2 - (1.0 / 120.0) * x3;
    num / den
}

/// Zoom policy for aspect-ratio-preserving pixel-asset canvases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AssetZoom {
    /// Fit inside the viewport with integer-pixel snapping for small pixel art (`>= 2×`).
    #[default]
    Fit,
    /// Fixed magnification scale in Q24.8 [`Fixed`] (clamped to `[0.25, 32.0]`).
    Scale(Fixed),
}

impl AssetZoom {
    /// Exact `1:1` native pixel zoom.
    pub const ACTUAL: Self = Self::Scale(Fixed::ONE);

    /// Construct a clamped fixed scale.
    #[inline]
    pub fn scale(scale: impl Into<Fixed>) -> Self {
        Self::Scale(scale.into().clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE))
    }

    /// Construct a clamped fixed scale from `f32`.
    #[inline]
    pub fn from_f32(scale: f32) -> Self {
        Self::Scale(Fixed::from_f32(scale).clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE))
    }

    /// Advance to the next step above `self` / `current_eff` on [`ZOOM_STEPS`].
    pub fn zoom_in(self, current_eff: Fixed) -> Self {
        let base = match self {
            Self::Fit => current_eff.max(MIN_ZOOM_SCALE),
            Self::Scale(z) => z,
        };
        let eps = Fixed::from_bits(3);
        let next = ZOOM_STEPS
            .iter()
            .copied()
            .find(|&s| s > base + eps)
            .unwrap_or(MAX_ZOOM_SCALE);
        Self::Scale(next)
    }

    /// Step down to the next step below `self` / `current_eff` on [`ZOOM_STEPS`].
    pub fn zoom_out(self, current_eff: Fixed) -> Self {
        let base = match self {
            Self::Fit => current_eff.max(MIN_ZOOM_SCALE),
            Self::Scale(z) => z,
        };
        let eps = Fixed::from_bits(3);
        let prev = ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&s| s < base - eps)
            .unwrap_or(MIN_ZOOM_SCALE);
        Self::Scale(prev)
    }

    /// Format a compact zoom badge label (e.g. `"Fit 8×"`, `"1×"`, `"0.5×"`)
    /// into a stack buffer with zero heap allocations.
    pub fn format_label(self, effective_scale: Fixed, buf: &mut [u8; 24]) -> &str {
        struct SliceWriter<'b> {
            buf: &'b mut [u8],
            len: usize,
        }
        impl fmt::Write for SliceWriter<'_> {
            fn write_str(&mut self, s: &str) -> fmt::Result {
                let bytes = s.as_bytes();
                let avail = self.buf.len().saturating_sub(self.len);
                let n = bytes.len().min(avail);
                self.buf[self.len..self.len + n].copy_from_slice(&bytes[..n]);
                self.len += n;
                Ok(())
            }
        }
        fn write_scale(w: &mut SliceWriter<'_>, s: Fixed) {
            let rounded = s.round();
            if (s - rounded).abs() <= Fixed::from_bits(10) && s >= Fixed::ONE {
                let _ = write!(w, "{}×", rounded.to_int().max(1));
                return;
            }
            let hundredths = ((i64::from(s.to_bits()) * 100 + 128) >> 8).max(1) as i32;
            let whole = hundredths / 100;
            let frac = hundredths % 100;
            if s >= Fixed::from_int(10) {
                let tenths = (frac + 5) / 10;
                if tenths >= 10 {
                    let _ = write!(w, "{}.0×", whole + 1);
                } else {
                    let _ = write!(w, "{whole}.{tenths}×");
                }
            } else if frac == 0 {
                let _ = write!(w, "{whole}×");
            } else if frac % 10 == 0 {
                let _ = write!(w, "{whole}.{}×", frac / 10);
            } else {
                let _ = write!(w, "{whole}.{frac:02}×");
            }
        }
        let mut writer = SliceWriter { buf, len: 0 };
        match self {
            Self::Fit => {
                let _ = writer.write_str("Fit ");
                write_scale(&mut writer, effective_scale.max(MIN_FIT_SCALE));
            }
            Self::Scale(z) => write_scale(&mut writer, z),
        }
        let len = writer.len;
        core::str::from_utf8(&buf[..len]).unwrap_or("1×")
    }

    /// Allocate a formatted zoom badge string (e.g. `"Fit 8×"`, `"4×"`).
    pub fn label(self, effective_scale: Fixed) -> String {
        let mut buf = [0u8; 24];
        String::from(self.format_label(effective_scale, &mut buf))
    }
}

/// How [`AssetViewport`](crate::AssetViewport) interprets wheel events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum WheelBehavior {
    /// Scroll wheel zooms in/out anchored at the pointer (default for desktop asset inspection).
    #[default]
    Zoom,
    /// Two-finger / scroll wheel pans in 2D (`Magnify` pinch still zooms around cursor).
    Pan,
}

/// Exact source-texture pixel sample under the pointer, including straight RGBA
/// channels and optional palette index for indexed (`I1`/`I2`/`I4`/`I8`) textures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AssetPixelSample {
    pub x: u16,
    pub y: u16,
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
    /// Palette entry index when the source texture uses an indexed sample format.
    pub palette_index: Option<u8>,
}

impl AssetPixelSample {
    /// Straight-alpha [`Color`] of the sampled pixel.
    #[inline]
    pub const fn color(self) -> Color {
        Color::rgba(self.r, self.g, self.b, self.a)
    }
}

/// Sample one exact source pixel (RGBA + optional palette index) from `tex`.
/// Returns `None` if `(x, y)` lies outside `[0, width) × [0, height)` or the
/// texture has no CPU-readable pixels.
pub fn sample_texture(tex: &Texture<'_>, x: u16, y: u16) -> Option<AssetPixelSample> {
    if x >= tex.width() || y >= tex.height() {
        return None;
    }
    let pixels = tex.read_pixels().ok()?;
    let ix = i32::from(x);
    let iy = i32::from(y);
    let color = pixels.get_pixel(ix, iy);
    let palette_index = pixels.get_index(ix, iy);
    Some(AssetPixelSample {
        x,
        y,
        r: color.r,
        g: color.g,
        b: color.b,
        a: color.a,
        palette_index,
    })
}

/// Sample one source pixel from `tex`, clamping out-of-bounds `(x, y)` to the
/// nearest edge pixel `[0, width - 1] × [0, height - 1]`. Returns `None` only
/// when `tex` has zero dimensions or unreadable storage.
pub fn sample_texture_clamped(tex: &Texture<'_>, x: i32, y: i32) -> Option<AssetPixelSample> {
    let w = tex.width();
    let h = tex.height();
    if w == 0 || h == 0 {
        return None;
    }
    let cx = x.clamp(0, i32::from(w - 1)) as u16;
    let cy = y.clamp(0, i32::from(h - 1)) as u16;
    sample_texture(tex, cx, cy)
}

/// Convenience helper returning `(r, g, b, a)` for an exact pixel in `tex`.
pub fn sample_texture_rgba(tex: &Texture<'_>, x: u16, y: u16) -> Option<(u8, u8, u8, u8)> {
    sample_texture(tex, x, y).map(|s| (s.r, s.g, s.b, s.a))
}

/// Highlighted source pixel with optional pulsing reticle animation driven by
/// `MonoClock` (for example bidirectional Diff table <-> viewport sync).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HighlightPixel {
    pub x: u16,
    pub y: u16,
    /// Monotonic timestamp (ms) when this highlight was focused.
    pub started_ms: u32,
    /// Full pulse cycle duration in milliseconds (`0` disables pulsing, staying at `255`).
    pub pulse_period_ms: u32,
    /// Optional semantic reticle color override (defaults to `palette.highlight_outline`).
    pub color: Option<ThemedColor>,
}

impl HighlightPixel {
    #[inline]
    pub const fn new(x: u16, y: u16) -> Self {
        Self {
            x,
            y,
            started_ms: 0,
            pulse_period_ms: HIGHLIGHT_PULSE_PERIOD_MS,
            color: None,
        }
    }

    #[inline]
    pub const fn with_started_ms(mut self, started_ms: u32) -> Self {
        self.started_ms = started_ms;
        self
    }

    #[inline]
    pub const fn with_pulse_period_ms(mut self, period_ms: u32) -> Self {
        self.pulse_period_ms = period_ms;
        self
    }

    #[inline]
    pub fn with_color(mut self, color: impl Into<ThemedColor>) -> Self {
        self.color = Some(color.into());
        self
    }

    /// Compute pulsing alpha in `[110, 255]` for monotonic timestamp `now_ms`.
    /// Starts at peak brightness (`255`) at `now_ms == started_ms`.
    #[inline]
    pub fn pulse_opacity(self, now_ms: u32) -> u8 {
        let period = self.pulse_period_ms;
        if period == 0 {
            return 255;
        }
        let elapsed = now_ms.wrapping_sub(self.started_ms) % period;
        let deg = ((u64::from(elapsed) * 360) / u64::from(period)) as i32;
        let cos = Fixed::cos_deg(Fixed::from_int(deg));
        let t = (cos + Fixed::ONE) / Fixed::from_int(2);
        let alpha = Fixed::from_int(110) + t * Fixed::from_int(145);
        alpha.round().to_int().clamp(110, 255) as u8
    }
}

/// Default viewport margin around a contained asset (`12px` for compact stages, `28px` otherwise).
#[inline]
pub fn default_viewport_padding(viewport_rect: Rect) -> Fixed {
    if viewport_rect.w < Fixed::from_int(180) || viewport_rect.h < Fixed::from_int(140) {
        Fixed::from_int(12)
    } else {
        Fixed::from_int(28)
    }
}

/// Compute aspect-ratio-preserving display bounds `(dst, effective_scale)` for
/// a `src_w × src_h` asset inside `canvas_rect` using pure `Fixed` math.
pub fn compute_contain_rect(
    canvas_rect: Rect,
    src_w: Fixed,
    src_h: Fixed,
    zoom: AssetZoom,
    pan_x: Fixed,
    pan_y: Fixed,
) -> (Rect, Fixed) {
    let pad = default_viewport_padding(canvas_rect);
    compute_contain_rect_padded(canvas_rect, src_w, src_h, pad, zoom, pan_x, pan_y)
}

/// Compute aspect-ratio-preserving display bounds with an explicit stage margin `pad`.
pub fn compute_contain_rect_padded(
    canvas_rect: Rect,
    src_w: Fixed,
    src_h: Fixed,
    pad: Fixed,
    zoom: AssetZoom,
    pan_x: Fixed,
    pan_y: Fixed,
) -> (Rect, Fixed) {
    let cw = canvas_rect.w.max(Fixed::ONE);
    let ch = canvas_rect.h.max(Fixed::ONE);
    let sw = src_w.max(Fixed::ONE);
    let sh = src_h.max(Fixed::ONE);
    let two = Fixed::from_int(2);
    let avail_w = (cw - pad * two).max(Fixed::from_int(8));
    let avail_h = (ch - pad * two).max(Fixed::from_int(8));

    let scale = match zoom {
        AssetZoom::Fit => {
            let raw = (avail_w / sw).min(avail_h / sh);
            if raw >= two {
                raw.floor().clamp(Fixed::ONE, MAX_ZOOM_SCALE)
            } else {
                raw.clamp(MIN_FIT_SCALE, MAX_ZOOM_SCALE)
            }
        }
        AssetZoom::Scale(z) => z.clamp(MIN_ZOOM_SCALE, MAX_ZOOM_SCALE),
    };

    let vis_w = (sw * scale).round().max(Fixed::ONE);
    let vis_h = (sh * scale).round().max(Fixed::ONE);
    let cx = canvas_rect.x + cw / two + pan_x;
    let cy = canvas_rect.y + ch / two + pan_y;
    let x = (cx - vis_w / two).floor();
    let y = (cy - vis_h / two).floor();
    (Rect::new(x, y, vis_w, vis_h), scale)
}

/// Expand a stage-local sprite `dst_local` by the fixed halo padding needed by
/// [`AssetSpriteView`](crate::AssetSpriteView)'s elevation shadow and 1px hairline border.
#[inline]
pub fn compute_sprite_bounds(dst_local: Rect) -> Rect {
    if dst_local.w <= Fixed::ZERO || dst_local.h <= Fixed::ZERO {
        return Rect::ZERO;
    }
    Rect::new(
        dst_local.x - Fixed::from_int(SPRITE_HALO_LEFT),
        dst_local.y - Fixed::from_int(SPRITE_HALO_TOP),
        dst_local.w + Fixed::from_int(SPRITE_HALO_LEFT + SPRITE_HALO_RIGHT),
        dst_local.h + Fixed::from_int(SPRITE_HALO_TOP + SPRITE_HALO_BOTTOM),
    )
}

/// Compute the bottom-right stage-local origin of the optional 1:1 corner loupe
/// for small pixel assets (`<= 96×96`) when zoomed `>= 3×`.
pub fn compute_loupe_origin(
    stage_rect: Rect,
    src_w: u16,
    src_h: u16,
    effective_scale: Fixed,
    bottom_reserve: Fixed,
) -> Option<Point> {
    if effective_scale < HOVER_OUTLINE_MIN_SCALE
        || stage_rect.w < Fixed::from_int(260)
        || stage_rect.h < Fixed::from_int(160)
        || src_w == 0
        || src_h == 0
        || src_w > 96
        || src_h > 96
    {
        return None;
    }
    let box_w = Fixed::from_int(i32::from(src_w).max(24) + 16);
    let box_h = Fixed::from_int(i32::from(src_h).max(24) + 16);
    let margin = Fixed::from_int(14);
    let bx = (stage_rect.w - box_w - margin).floor().max(Fixed::ZERO);
    let by = (stage_rect.h - box_h - margin - bottom_reserve)
        .floor()
        .max(Fixed::ZERO);
    Some(Point::new(bx, by))
}

/// Resolved pure-`Fixed` projection between source asset pixels and screen /
/// viewport-local coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportProjection {
    pub viewport_rect: Rect,
    pub asset_rect: Rect,
    pub content_w: Fixed,
    pub content_h: Fixed,
    pub scale: Fixed,
    pub pan_x: Fixed,
    pub pan_y: Fixed,
}

impl Default for ViewportProjection {
    fn default() -> Self {
        Self {
            viewport_rect: Rect::ZERO,
            asset_rect: Rect::ZERO,
            content_w: Fixed::ONE,
            content_h: Fixed::ONE,
            scale: Fixed::ONE,
            pan_x: Fixed::ZERO,
            pan_y: Fixed::ZERO,
        }
    }
}

impl ViewportProjection {
    /// Compute the projection using [`default_viewport_padding`].
    pub fn compute(
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        zoom: AssetZoom,
        pan_x: Fixed,
        pan_y: Fixed,
    ) -> Self {
        let pad = default_viewport_padding(viewport_rect);
        Self::compute_padded(viewport_rect, content_w, content_h, pad, zoom, pan_x, pan_y)
    }

    /// Compute the projection with an explicit viewport margin `pad`.
    pub fn compute_padded(
        viewport_rect: Rect,
        content_w: Fixed,
        content_h: Fixed,
        pad: Fixed,
        zoom: AssetZoom,
        pan_x: Fixed,
        pan_y: Fixed,
    ) -> Self {
        let (asset_rect, scale) = compute_contain_rect_padded(
            viewport_rect,
            content_w,
            content_h,
            pad,
            zoom,
            pan_x,
            pan_y,
        );
        Self {
            viewport_rect,
            asset_rect,
            content_w: content_w.max(Fixed::ONE),
            content_h: content_h.max(Fixed::ONE),
            scale,
            pan_x,
            pan_y,
        }
    }

    /// Destination asset rectangle expressed in viewport-local coordinates.
    #[inline]
    pub fn asset_rect_local(&self) -> Rect {
        Rect::new(
            self.asset_rect.x - self.viewport_rect.x,
            self.asset_rect.y - self.viewport_rect.y,
            self.asset_rect.w,
            self.asset_rect.h,
        )
    }

    /// Project a continuous source-pixel coordinate `(px, py)` to screen space.
    #[inline]
    pub fn pixel_to_screen(&self, px: Fixed, py: Fixed) -> Point {
        Point::new(
            self.asset_rect.x + mul_div_fixed(px, self.asset_rect.w, self.content_w),
            self.asset_rect.y + mul_div_fixed(py, self.asset_rect.h, self.content_h),
        )
    }

    /// Project the center `(px + 0.5, py + 0.5)` of integer source pixel `(px, py)` to screen space.
    #[inline]
    pub fn pixel_center_to_screen(&self, px: u16, py: u16) -> Point {
        self.pixel_to_screen(
            Fixed::from_int(i32::from(px)) + Fixed::HALF,
            Fixed::from_int(i32::from(py)) + Fixed::HALF,
        )
    }

    /// Compute the exact screen-space bounding rectangle of integer source pixel `(px, py)`.
    #[inline]
    pub fn pixel_rect_screen(&self, px: u16, py: u16) -> Rect {
        let cell_w = self.asset_rect.w / self.content_w;
        let cell_h = self.asset_rect.h / self.content_h;
        let x = self.asset_rect.x
            + mul_div_fixed(
                Fixed::from_int(i32::from(px)),
                self.asset_rect.w,
                self.content_w,
            )
            .floor();
        let y = self.asset_rect.y
            + mul_div_fixed(
                Fixed::from_int(i32::from(py)),
                self.asset_rect.h,
                self.content_h,
            )
            .floor();
        Rect::new(
            x,
            y,
            cell_w.ceil().max(Fixed::from_int(2)),
            cell_h.ceil().max(Fixed::from_int(2)),
        )
    }

    /// Compute the viewport-local bounding rectangle of integer source pixel `(px, py)`.
    #[inline]
    pub fn pixel_rect_local(&self, px: u16, py: u16) -> Rect {
        let r = self.pixel_rect_screen(px, py);
        Rect::new(
            r.x - self.viewport_rect.x,
            r.y - self.viewport_rect.y,
            r.w,
            r.h,
        )
    }

    /// Project a continuous screen-space point to continuous source-pixel coordinates.
    #[inline]
    pub fn screen_to_pixel_f(&self, screen: Point) -> Point {
        let dx = screen.x - self.asset_rect.x;
        let dy = screen.y - self.asset_rect.y;
        Point::new(
            mul_div_fixed(dx, self.content_w, self.asset_rect.w),
            mul_div_fixed(dy, self.content_h, self.asset_rect.h),
        )
    }

    /// Map a screen-space point to an exact integer source pixel `(x, y)`,
    /// returning `None` if `screen` lies outside the rendered asset rectangle.
    pub fn screen_to_pixel(&self, screen: Point) -> Option<(u16, u16)> {
        if self.asset_rect.w <= Fixed::ZERO || self.asset_rect.h <= Fixed::ZERO {
            return None;
        }
        let dx = screen.x - self.asset_rect.x;
        let dy = screen.y - self.asset_rect.y;
        if dx < Fixed::ZERO
            || dy < Fixed::ZERO
            || dx >= self.asset_rect.w
            || dy >= self.asset_rect.h
        {
            return None;
        }
        let src_w = self.content_w.round().to_int().max(1);
        let src_h = self.content_h.round().to_int().max(1);
        let px =
            (i64::from(dx.to_bits()) * i64::from(src_w)) / i64::from(self.asset_rect.w.to_bits());
        let py =
            (i64::from(dy.to_bits()) * i64::from(src_h)) / i64::from(self.asset_rect.h.to_bits());
        Some((
            px.clamp(0, i64::from(src_w - 1)) as u16,
            py.clamp(0, i64::from(src_h - 1)) as u16,
        ))
    }

    /// Map a screen-space point to a source pixel, clamping coordinates outside
    /// the rendered asset to the nearest border pixel.
    pub fn screen_to_pixel_clamped(&self, screen: Point) -> Option<(u16, u16)> {
        if self.asset_rect.w <= Fixed::ZERO || self.asset_rect.h <= Fixed::ZERO {
            return None;
        }
        let src_w = self.content_w.round().to_int().max(1);
        let src_h = self.content_h.round().to_int().max(1);
        let dx = screen.x - self.asset_rect.x;
        let dy = screen.y - self.asset_rect.y;
        let px = if dx <= Fixed::ZERO {
            0
        } else {
            (i64::from(dx.to_bits()) * i64::from(src_w)) / i64::from(self.asset_rect.w.to_bits())
        };
        let py = if dy <= Fixed::ZERO {
            0
        } else {
            (i64::from(dy.to_bits()) * i64::from(src_h)) / i64::from(self.asset_rect.h.to_bits())
        };
        Some((
            px.clamp(0, i64::from(src_w - 1)) as u16,
            py.clamp(0, i64::from(src_h - 1)) as u16,
        ))
    }

    /// Map a viewport-local point `(local_x, local_y)` to an exact source pixel.
    #[inline]
    pub fn local_to_pixel(&self, local: Point) -> Option<(u16, u16)> {
        self.screen_to_pixel(Point::new(
            self.viewport_rect.x + local.x,
            self.viewport_rect.y + local.y,
        ))
    }

    /// Sample `tex` at a screen-space point.
    #[inline]
    pub fn sample_at_screen(&self, tex: &Texture<'_>, screen: Point) -> Option<AssetPixelSample> {
        let (x, y) = self.screen_to_pixel(screen)?;
        sample_texture(tex, x, y)
    }

    /// Sample `tex` at a viewport-local point.
    #[inline]
    pub fn sample_at_local(&self, tex: &Texture<'_>, local: Point) -> Option<AssetPixelSample> {
        let (x, y) = self.local_to_pixel(local)?;
        sample_texture(tex, x, y)
    }
}

#[cfg(kani)]
#[path = "../proofs/kani/projection.rs"]
mod kani_proofs;
