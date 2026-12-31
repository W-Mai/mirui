use super::{SafeAreaInsets, saturating_u16_from_u32};
use crate::types::{Fixed, Fixed64};

/// Resampling filter used when presenting a backing framebuffer whose physical
/// resolution differs from the host drawable size.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PresentFilter {
    /// Smooth bilinear filtering (default for UI and fractional scaling).
    #[default]
    Linear,
    /// Crisp nearest-neighbor sampling (ideal for pixel art and voxel stages).
    Nearest,
}

/// How a [`ScalePolicy::Virtual`] viewport fits inside a differently shaped host drawable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VirtualFit {
    /// Preserve aspect ratio inside the host drawable with letterboxing or pillarboxing.
    #[default]
    Contain,
    /// Fill the host drawable uniformly while preserving aspect ratio (edges may crop).
    Cover,
    /// Stretch independently along X and Y to fill the host drawable exactly.
    Stretch,
}

/// Unified presentation resolution and scaling policy across windowed, mobile, and Web surfaces.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScalePolicy {
    /// Follow the host's native logical viewport and device pixel ratio.
    #[default]
    Native,
    /// Snap logical-to-physical scale to a bounded integer (`1..=max_scale`),
    /// stepping down (and proportionally shrinking at `1×` if needed) to stay
    /// within `max_pixels`.
    Integer {
        max_scale: u8,
        max_pixels: Option<u32>,
    },
    /// Keep a 1:1 logical-to-physical ratio (`scale == Fixed::ONE`) whose
    /// backing framebuffer fits within `max_bytes` while matching the host
    /// aspect ratio.
    ByteBudget { max_bytes: usize },
    /// Render at a fixed 1:1 virtual resolution `size = (width, height)` fitted
    /// into the host drawable according to `fit`.
    Virtual { size: (u16, u16), fit: VirtualFit },
}

impl ScalePolicy {
    /// Snap logical-to-physical scale to a bounded integer (`1..=max_scale`)
    /// without an explicit pixel cap.
    pub const fn integer(max_scale: u8) -> Self {
        Self::Integer {
            max_scale,
            max_pixels: None,
        }
    }

    /// Snap logical-to-physical scale to a bounded integer (`1..=max_scale`)
    /// while stepping down to stay within `max_pixels`.
    pub const fn integer_capped(max_scale: u8, max_pixels: u32) -> Self {
        Self::Integer {
            max_scale,
            max_pixels: Some(max_pixels),
        }
    }

    /// Keep a 1:1 logical-to-physical framebuffer matching host aspect ratio
    /// within `max_bytes`.
    pub const fn byte_budget(max_bytes: usize) -> Self {
        Self::ByteBudget { max_bytes }
    }

    /// Render at a fixed virtual resolution `(width, height)` fitted inside the
    /// host drawable with aspect-preserving letterboxing/pillarboxing.
    pub const fn virtual_contain(width: u16, height: u16) -> Self {
        Self::Virtual {
            size: (width, height),
            fit: VirtualFit::Contain,
        }
    }

    /// Render at a fixed virtual resolution `(width, height)` scaled uniformly
    /// to fill the host drawable (cropping overhanging edges).
    pub const fn virtual_cover(width: u16, height: u16) -> Self {
        Self::Virtual {
            size: (width, height),
            fit: VirtualFit::Cover,
        }
    }

    /// Render at a fixed virtual resolution `(width, height)` stretched to fill
    /// the host drawable independently along X and Y.
    pub const fn virtual_stretch(width: u16, height: u16) -> Self {
        Self::Virtual {
            size: (width, height),
            fit: VirtualFit::Stretch,
        }
    }
}

/// Resolved logical viewport, backing physical framebuffer size, and host
/// destination presentation rectangle produced by [`resolve_presentation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedPresentation {
    pub logical_width: u16,
    pub logical_height: u16,
    pub physical_width: u16,
    pub physical_height: u16,
    pub scale: Fixed,
    /// Destination rectangle `[x, y, width, height]` inside `host_physical`.
    /// May extend outside `[0, host_physical]` under [`VirtualFit::Cover`].
    pub present_rect: [i32; 4],
    /// Host drawable dimensions `[width, height]` in physical pixels.
    pub host_physical: [u32; 2],
}

impl ResolvedPresentation {
    /// Whether `present_rect` covers the entire host drawable with no letterbox bars or crop.
    #[inline]
    pub const fn covers_host(&self) -> bool {
        self.present_rect[0] == 0
            && self.present_rect[1] == 0
            && self.present_rect[2] > 0
            && self.present_rect[3] > 0
            && self.present_rect[2] as u32 == self.host_physical[0]
            && self.present_rect[3] as u32 == self.host_physical[1]
    }

    /// Whether the backing framebuffer matches the host drawable 1:1 with no resampling.
    #[inline]
    pub const fn is_exact_size(&self) -> bool {
        self.covers_host()
            && self.physical_width as u32 == self.host_physical[0]
            && self.physical_height as u32 == self.host_physical[1]
    }

    /// Map a point in host physical pixels into the surface's logical coordinate space.
    pub fn map_physical_point(&self, x: Fixed, y: Fixed) -> (Fixed, Fixed) {
        let [rx, ry, rw, rh] = self.present_rect;
        let rw = rw.max(1);
        let rh = rh.max(1);
        let lx = (Fixed64::from_fixed(x) - Fixed64::from_int(i64::from(rx)))
            * Fixed64::from_int(i64::from(self.logical_width))
            / Fixed64::from_int(i64::from(rw));
        let ly = (Fixed64::from_fixed(y) - Fixed64::from_int(i64::from(ry)))
            * Fixed64::from_int(i64::from(self.logical_height))
            / Fixed64::from_int(i64::from(rh));
        (lx.to_fixed(), ly.to_fixed())
    }

    /// Map a point in an arbitrary host coordinate space `(host_width, host_height)`
    /// (such as CSS pixels or SDL window coordinates) into resolved logical coordinates.
    pub fn map_host_point(
        &self,
        x: Fixed,
        y: Fixed,
        (host_width, host_height): (Fixed, Fixed),
    ) -> (Fixed, Fixed) {
        let hw = host_width.max(Fixed::ONE);
        let hh = host_height.max(Fixed::ONE);
        if self.covers_host() {
            let lx = if hw == Fixed::from(self.logical_width) {
                x
            } else {
                (Fixed64::from_fixed(x) * Fixed64::from_int(i64::from(self.logical_width))
                    / Fixed64::from_fixed(hw))
                .to_fixed()
            };
            let ly = if hh == Fixed::from(self.logical_height) {
                y
            } else {
                (Fixed64::from_fixed(y) * Fixed64::from_int(i64::from(self.logical_height))
                    / Fixed64::from_fixed(hh))
                .to_fixed()
            };
            return (lx, ly);
        }
        let px = Fixed64::from_fixed(x)
            * Fixed64::from_int(i64::from(self.host_physical[0].max(1)))
            / Fixed64::from_fixed(hw);
        let py = Fixed64::from_fixed(y)
            * Fixed64::from_int(i64::from(self.host_physical[1].max(1)))
            / Fixed64::from_fixed(hh);
        let [rx, ry, rw, rh] = self.present_rect;
        let lx = (px - Fixed64::from_int(i64::from(rx)))
            * Fixed64::from_int(i64::from(self.logical_width))
            / Fixed64::from_int(i64::from(rw.max(1)));
        let ly = (py - Fixed64::from_int(i64::from(ry)))
            * Fixed64::from_int(i64::from(self.logical_height))
            / Fixed64::from_int(i64::from(rh.max(1)));
        (lx.to_fixed(), ly.to_fixed())
    }

    /// Map a rectangle in resolved logical coordinates back into host coordinate
    /// space `(host_width, host_height)` (inverse of [`Self::map_host_point`],
    /// e.g. for `SDL_SetTextInputRect` window coordinates).
    pub fn map_logical_rect_to_host(
        &self,
        rect: crate::types::Rect,
        (host_width, host_height): (Fixed, Fixed),
    ) -> (i32, i32, u32, u32) {
        let hw = host_width.max(Fixed::ONE);
        let hh = host_height.max(Fixed::ONE);
        let lw = Fixed64::from_int(i64::from(self.logical_width.max(1)));
        let lh = Fixed64::from_int(i64::from(self.logical_height.max(1)));
        let (hx0, hy0, hx1, hy1) = if self.covers_host() {
            let sx = Fixed64::from_fixed(hw) / lw;
            let sy = Fixed64::from_fixed(hh) / lh;
            (
                Fixed64::from_fixed(rect.x) * sx,
                Fixed64::from_fixed(rect.y) * sy,
                Fixed64::from_fixed(rect.x + rect.w) * sx,
                Fixed64::from_fixed(rect.y + rect.h) * sy,
            )
        } else {
            let [rx, ry, rw, rh] = self.present_rect;
            let phys_w = Fixed64::from_int(i64::from(self.host_physical[0].max(1)));
            let phys_h = Fixed64::from_int(i64::from(self.host_physical[1].max(1)));
            let map_x = |lx: Fixed| {
                let px = Fixed64::from_int(i64::from(rx))
                    + Fixed64::from_fixed(lx) * Fixed64::from_int(i64::from(rw.max(1))) / lw;
                px * Fixed64::from_fixed(hw) / phys_w
            };
            let map_y = |ly: Fixed| {
                let py = Fixed64::from_int(i64::from(ry))
                    + Fixed64::from_fixed(ly) * Fixed64::from_int(i64::from(rh.max(1))) / lh;
                py * Fixed64::from_fixed(hh) / phys_h
            };
            (
                map_x(rect.x),
                map_y(rect.y),
                map_x(rect.x + rect.w),
                map_y(rect.y + rect.h),
            )
        };
        let x0 = hx0.to_fixed().round().to_int();
        let y0 = hy0.to_fixed().round().to_int();
        let x1 = hx1.to_fixed().round().to_int();
        let y1 = hy1.to_fixed().round().to_int();
        (
            x0,
            y0,
            x1.saturating_sub(x0).max(1) as u32,
            y1.saturating_sub(y0).max(1) as u32,
        )
    }

    /// Map a pixel-space delta (such as trackpad scroll delta) from host physical
    /// pixels into resolved logical units.
    pub fn map_physical_delta(&self, dx: Fixed, dy: Fixed) -> (Fixed, Fixed) {
        let [_, _, rw, rh] = self.present_rect;
        let ldx = Fixed64::from_fixed(dx) * Fixed64::from_int(i64::from(self.logical_width))
            / Fixed64::from_int(i64::from(rw.max(1)));
        let ldy = Fixed64::from_fixed(dy) * Fixed64::from_int(i64::from(self.logical_height))
            / Fixed64::from_int(i64::from(rh.max(1)));
        (ldx.to_fixed(), ldy.to_fixed())
    }

    /// Map a delta from host coordinates `(host_width, host_height)` into resolved logical units.
    pub fn map_host_delta(
        &self,
        dx: Fixed,
        dy: Fixed,
        (host_width, host_height): (Fixed, Fixed),
    ) -> (Fixed, Fixed) {
        let hw = host_width.max(Fixed::ONE);
        let hh = host_height.max(Fixed::ONE);
        if self.covers_host() {
            let ldx = (Fixed64::from_fixed(dx) * Fixed64::from_int(i64::from(self.logical_width))
                / Fixed64::from_fixed(hw))
            .to_fixed();
            let ldy = (Fixed64::from_fixed(dy) * Fixed64::from_int(i64::from(self.logical_height))
                / Fixed64::from_fixed(hh))
            .to_fixed();
            return (ldx, ldy);
        }
        let pdx = Fixed64::from_fixed(dx)
            * Fixed64::from_int(i64::from(self.host_physical[0].max(1)))
            / Fixed64::from_fixed(hw);
        let pdy = Fixed64::from_fixed(dy)
            * Fixed64::from_int(i64::from(self.host_physical[1].max(1)))
            / Fixed64::from_fixed(hh);
        let [_, _, rw, rh] = self.present_rect;
        let ldx = pdx * Fixed64::from_int(i64::from(self.logical_width))
            / Fixed64::from_int(i64::from(rw.max(1)));
        let ldy = pdy * Fixed64::from_int(i64::from(self.logical_height))
            / Fixed64::from_int(i64::from(rh.max(1)));
        (ldx.to_fixed(), ldy.to_fixed())
    }

    /// Map host physical safe-area insets `[top, right, bottom, left]` into resolved
    /// logical insets, accounting for letterboxing ([`VirtualFit::Contain`]) and
    /// edge cropping ([`VirtualFit::Cover`]).
    pub fn map_physical_safe_area(&self, insets_px: [i32; 4]) -> SafeAreaInsets {
        let [top_px, right_px, bottom_px, left_px] = insets_px.map(|v| v.max(0));
        let [rx, ry, rw, rh] = self.present_rect;
        let rw = rw.max(1);
        let rh = rh.max(1);
        let host_w = i64::from(self.host_physical[0].max(1));
        let host_h = i64::from(self.host_physical[1].max(1));

        let eff_top = (i64::from(top_px) - i64::from(ry)).max(0);
        let eff_left = (i64::from(left_px) - i64::from(rx)).max(0);
        let eff_bottom = (i64::from(ry) + i64::from(rh) - (host_h - i64::from(bottom_px))).max(0);
        let eff_right = (i64::from(rx) + i64::from(rw) - (host_w - i64::from(right_px))).max(0);

        let scale_axis = |px: i64, logical: u16, span: i32| -> Fixed {
            if px <= 0 {
                return Fixed::ZERO;
            }
            (Fixed64::from_int(px) * Fixed64::from_int(i64::from(logical))
                / Fixed64::from_int(i64::from(span)))
            .to_fixed()
        };

        SafeAreaInsets {
            top: scale_axis(eff_top, self.logical_height, rh),
            right: scale_axis(eff_right, self.logical_width, rw),
            bottom: scale_axis(eff_bottom, self.logical_height, rh),
            left: scale_axis(eff_left, self.logical_width, rw),
        }
    }

    /// Map host-space safe-area insets (e.g. CSS pixels or native logical points)
    /// into resolved logical coordinates.
    pub fn map_host_safe_area(
        &self,
        insets: SafeAreaInsets,
        (host_width, host_height): (Fixed, Fixed),
    ) -> SafeAreaInsets {
        let hw = host_width.max(Fixed::ONE);
        let hh = host_height.max(Fixed::ONE);
        if self.covers_host() {
            let scale_x = |v: Fixed| {
                if v <= Fixed::ZERO {
                    Fixed::ZERO
                } else {
                    (Fixed64::from_fixed(v) * Fixed64::from_int(i64::from(self.logical_width))
                        / Fixed64::from_fixed(hw))
                    .to_fixed()
                }
            };
            let scale_y = |v: Fixed| {
                if v <= Fixed::ZERO {
                    Fixed::ZERO
                } else {
                    (Fixed64::from_fixed(v) * Fixed64::from_int(i64::from(self.logical_height))
                        / Fixed64::from_fixed(hh))
                    .to_fixed()
                }
            };
            return SafeAreaInsets {
                top: scale_y(insets.top),
                right: scale_x(insets.right),
                bottom: scale_y(insets.bottom),
                left: scale_x(insets.left),
            };
        }
        let host_w = Fixed64::from_int(i64::from(self.host_physical[0].max(1)));
        let host_h = Fixed64::from_int(i64::from(self.host_physical[1].max(1)));
        let to_px = |v: Fixed, host_phys: Fixed64, host_ext: Fixed| -> i32 {
            if v <= Fixed::ZERO {
                0
            } else {
                round_fixed64_to_i64(
                    Fixed64::from_fixed(v) * host_phys / Fixed64::from_fixed(host_ext),
                )
                .clamp(0, i64::from(i32::MAX)) as i32
            }
        };
        self.map_physical_safe_area([
            to_px(insets.top, host_h, hh),
            to_px(insets.right, host_w, hw),
            to_px(insets.bottom, host_h, hh),
            to_px(insets.left, host_w, hw),
        ])
    }

    /// Map a logical point `(lx, ly)` back into host coordinate space `(host_width, host_height)`
    /// (for positioning native IME candidates or overlays).
    pub fn unmap_to_host_point(
        &self,
        lx: Fixed,
        ly: Fixed,
        (host_width, host_height): (Fixed, Fixed),
    ) -> (Fixed, Fixed) {
        let [rx, ry, rw, rh] = self.present_rect;
        let lw = i64::from(self.logical_width.max(1));
        let lh = i64::from(self.logical_height.max(1));
        let host_w = i64::from(self.host_physical[0].max(1));
        let host_h = i64::from(self.host_physical[1].max(1));
        let px = Fixed64::from_int(i64::from(rx))
            + Fixed64::from_fixed(lx) * Fixed64::from_int(i64::from(rw)) / Fixed64::from_int(lw);
        let py = Fixed64::from_int(i64::from(ry))
            + Fixed64::from_fixed(ly) * Fixed64::from_int(i64::from(rh)) / Fixed64::from_int(lh);
        let hx = px * Fixed64::from_fixed(host_width.max(Fixed::ONE)) / Fixed64::from_int(host_w);
        let hy = py * Fixed64::from_fixed(host_height.max(Fixed::ONE)) / Fixed64::from_int(host_h);
        (hx.to_fixed(), hy.to_fixed())
    }

    /// Compute normalized device coordinates `[x0, y0, x1, y1]` (Y-up, `[-1, 1]`)
    /// for presenting `present_rect` inside `host_physical` on a GPU fullscreen pass.
    pub fn ndc_quad(&self) -> [f32; 4] {
        let [rx, ry, rw, rh] = self.present_rect;
        let hw = self.host_physical[0].max(1) as f32;
        let hh = self.host_physical[1].max(1) as f32;
        let x0 = (rx as f32 / hw) * 2.0 - 1.0;
        let x1 = ((rx + rw) as f32 / hw) * 2.0 - 1.0;
        let y1 = 1.0 - (ry as f32 / hh) * 2.0;
        let y0 = 1.0 - ((ry + rh) as f32 / hh) * 2.0;
        [x0, y0, x1, y1]
    }
}

#[inline]
const fn round_fixed64_to_i64(value: Fixed64) -> i64 {
    value.to_bits().saturating_add(1 << 15) >> 16
}

/// Pure `no_std` aspect-preserving dimensions fitting within `max_pixels`.
fn budget_aspect_size(host_w: u32, host_h: u32, max_pixels: u64) -> (u16, u16) {
    let host_w = host_w.max(1);
    let host_h = host_h.max(1);
    let max_pixels = max_pixels.max(1);
    if u64::from(host_w) * u64::from(host_h) <= max_pixels
        && host_w <= u32::from(u16::MAX)
        && host_h <= u32::from(u16::MAX)
    {
        return (host_w as u16, host_h as u16);
    }
    let area = u128::from(max_pixels);
    let hw = u128::from(host_w);
    let hh = u128::from(host_h);
    let mut w = ((area * hw) / hh).isqrt().clamp(1, u128::from(u16::MAX)) as u32;
    let mut h = ((area * hh) / hw).isqrt().clamp(1, u128::from(u16::MAX)) as u32;
    while u64::from(w) * u64::from(h) > max_pixels && (w > 1 || h > 1) {
        if u64::from(w) * u64::from(host_h) >= u64::from(h) * u64::from(host_w) && w > 1 {
            w -= 1;
        } else if h > 1 {
            h -= 1;
        } else {
            w -= 1;
        }
    }
    (w as u16, h as u16)
}

/// Resolve logical size, backing physical framebuffer size, scale, and presentation
/// rectangle from host drawable dimensions, native device pixel ratio, and policy.
///
/// Pure `no_std`, zero allocations.
pub fn resolve_presentation(
    host_physical: [u32; 2],
    device_scale: Fixed,
    policy: ScalePolicy,
    bytes_per_pixel: usize,
) -> ResolvedPresentation {
    let host_w = host_physical[0].max(1);
    let host_h = host_physical[1].max(1);
    let dpr = if device_scale.is_positive() {
        device_scale
    } else {
        Fixed::ONE
    };
    let full_rect = [
        0,
        0,
        i32::try_from(host_w).unwrap_or(i32::MAX),
        i32::try_from(host_h).unwrap_or(i32::MAX),
    ];

    match policy {
        ScalePolicy::Native => {
            let physical_width = saturating_u16_from_u32(host_w).max(1);
            let physical_height = saturating_u16_from_u32(host_h).max(1);
            let logical_width = round_fixed64_to_i64(
                Fixed64::from_int(i64::from(physical_width)) / Fixed64::from_fixed(dpr),
            )
            .clamp(1, i64::from(u16::MAX)) as u16;
            let logical_height = round_fixed64_to_i64(
                Fixed64::from_int(i64::from(physical_height)) / Fixed64::from_fixed(dpr),
            )
            .clamp(1, i64::from(u16::MAX)) as u16;
            ResolvedPresentation {
                logical_width,
                logical_height,
                physical_width,
                physical_height,
                scale: dpr,
                present_rect: full_rect,
                host_physical: [host_w, host_h],
            }
        }
        ScalePolicy::Integer {
            max_scale,
            max_pixels,
        } => {
            let base_lw = round_fixed64_to_i64(
                Fixed64::from_int(i64::from(host_w)) / Fixed64::from_fixed(dpr),
            )
            .clamp(1, i64::from(u16::MAX)) as u16;
            let base_lh = round_fixed64_to_i64(
                Fixed64::from_int(i64::from(host_h)) / Fixed64::from_fixed(dpr),
            )
            .clamp(1, i64::from(u16::MAX)) as u16;
            let cap = i32::from(max_scale.max(1));
            // Small tolerance handles host rounding like 1599 / 800 without rounding 1.5 up to 2.
            let mut s = (dpr + Fixed::from_ratio(1, 32))
                .trunc_to_int()
                .clamp(1, cap) as u32;
            while s > 1
                && (u32::from(base_lw) * s > u32::from(u16::MAX)
                    || u32::from(base_lh) * s > u32::from(u16::MAX))
            {
                s -= 1;
            }
            if let Some(limit) = max_pixels {
                let limit = u64::from(limit.max(1));
                while s > 1
                    && u64::from(base_lw) * u64::from(s) * u64::from(base_lh) * u64::from(s) > limit
                {
                    s -= 1;
                }
                if u64::from(base_lw) * u64::from(s) * u64::from(base_lh) * u64::from(s) > limit {
                    let (bw, bh) =
                        budget_aspect_size(u32::from(base_lw), u32::from(base_lh), limit);
                    return ResolvedPresentation {
                        logical_width: bw,
                        logical_height: bh,
                        physical_width: bw,
                        physical_height: bh,
                        scale: Fixed::ONE,
                        present_rect: full_rect,
                        host_physical: [host_w, host_h],
                    };
                }
            }
            let physical_width = (u32::from(base_lw) * s).min(u32::from(u16::MAX)) as u16;
            let physical_height = (u32::from(base_lh) * s).min(u32::from(u16::MAX)) as u16;
            ResolvedPresentation {
                logical_width: base_lw,
                logical_height: base_lh,
                physical_width,
                physical_height,
                scale: Fixed::from_int(s as i32),
                present_rect: full_rect,
                host_physical: [host_w, host_h],
            }
        }
        ScalePolicy::ByteBudget { max_bytes } => {
            let bpp = bytes_per_pixel.max(1);
            let max_pixels = (max_bytes / bpp).max(1) as u64;
            let (w, h) = budget_aspect_size(host_w, host_h, max_pixels);
            ResolvedPresentation {
                logical_width: w,
                logical_height: h,
                physical_width: w,
                physical_height: h,
                scale: Fixed::ONE,
                present_rect: full_rect,
                host_physical: [host_w, host_h],
            }
        }
        ScalePolicy::Virtual { size, fit } => {
            let vw = size.0.max(1);
            let vh = size.1.max(1);
            let present_rect = match fit {
                VirtualFit::Stretch => full_rect,
                VirtualFit::Contain => {
                    let lhs = u64::from(host_w) * u64::from(vh);
                    let rhs = u64::from(host_h) * u64::from(vw);
                    let (rw, rh) = if lhs <= rhs {
                        let rh = ((lhs + u64::from(vw) / 2) / u64::from(vw))
                            .clamp(1, u64::from(host_h)) as u32;
                        (host_w, rh)
                    } else {
                        let rw = ((rhs + u64::from(vh) / 2) / u64::from(vh))
                            .clamp(1, u64::from(host_w)) as u32;
                        (rw, host_h)
                    };
                    let rx = (i64::from(host_w) - i64::from(rw)) / 2;
                    let ry = (i64::from(host_h) - i64::from(rh)) / 2;
                    [rx as i32, ry as i32, rw as i32, rh as i32]
                }
                VirtualFit::Cover => {
                    let lhs = u64::from(host_w) * u64::from(vh);
                    let rhs = u64::from(host_h) * u64::from(vw);
                    let (rw, rh) = if lhs >= rhs {
                        let rh = ((lhs + u64::from(vw) / 2) / u64::from(vw))
                            .clamp(u64::from(host_h), i32::MAX as u64)
                            as u32;
                        (host_w, rh)
                    } else {
                        let rw = ((rhs + u64::from(vh) / 2) / u64::from(vh))
                            .clamp(u64::from(host_w), i32::MAX as u64)
                            as u32;
                        (rw, host_h)
                    };
                    let rx = (i64::from(host_w) - i64::from(rw)) / 2;
                    let ry = (i64::from(host_h) - i64::from(rh)) / 2;
                    [rx as i32, ry as i32, rw as i32, rh as i32]
                }
            };
            ResolvedPresentation {
                logical_width: vw,
                logical_height: vh,
                physical_width: vw,
                physical_height: vh,
                scale: Fixed::ONE,
                present_rect,
                host_physical: [host_w, host_h],
            }
        }
    }
}

#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScaleMode {
    AutoDpi { baseline_dpi: u32 },
    Fixed(Fixed),
}

#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
impl Default for ScaleMode {
    fn default() -> Self {
        ScaleMode::AutoDpi { baseline_dpi: 96 }
    }
}

#[cfg(any(
    test,
    all(any(feature = "linux-fb", feature = "linux-drm"), target_os = "linux"),
    all(feature = "nuttx", target_os = "nuttx"),
))]
pub(crate) fn compute_scale(
    mode: ScaleMode,
    xres: u16,
    yres: u16,
    width_mm: u32,
    height_mm: u32,
) -> Fixed {
    let ScaleMode::AutoDpi { baseline_dpi } = mode else {
        let ScaleMode::Fixed(s) = mode else {
            unreachable!()
        };
        return s;
    };
    if width_mm == 0 || height_mm == 0 || baseline_dpi == 0 {
        return Fixed::ONE;
    }
    let dpi_x = (xres as u32 * 254) / (width_mm * 10);
    let dpi_y = (yres as u32 * 254) / (height_mm * 10);
    let dpi = dpi_x.max(dpi_y);
    if dpi == 0 {
        return Fixed::ONE;
    }
    let raw = Fixed::from_int(dpi as i32) / Fixed::from_int(baseline_dpi as i32);
    let quarters = (raw * Fixed::from_int(4)).to_int().clamp(4, 16);
    Fixed::from_int(quarters) / Fixed::from_int(4)
}

#[cfg(test)]
#[path = "../../tests/unit/surface/scale.rs"]
mod tests;
