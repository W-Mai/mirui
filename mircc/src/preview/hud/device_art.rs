//! Cached procedural HiDPI hardware artwork for [`StageFrameKind`] enclosures.
//!
//! Renders fine device fittings (tapered ribbed watch straps, 135° brushed
//! circular bezel with 60 radial index ticks, knurled crown and 21°-tilted
//! pusher, 3D handheld controls, double-bevel bar trim with faded acoustic dot
//! grilles, and hardware-agnostic precision development module PCB hardware)
//! once per `(kind, screen_size, dpr, palette)` into a 4-slot thread-local LRU
//! of `Texture<'static>`.
//!
//! Every color resolves through [`Theme`] semantic [`ColorToken`]s—no scattered
//! raw RGB literals and no vendor/chip branding. The interior screen opening of
//! every cached texture is guaranteed transparent (`alpha == 0`) so the Guest
//! framebuffer composites cleanly with zero interior overdraw.

use std::cell::RefCell;

use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::types::Color;
use mirui::ui::theme::Theme;

use super::stage::StageFrameKind;
use super::style::{
    CANVAS, CASE_CONTACT, CASE_EDGE, CASE_GLASS, CASE_HIGHLIGHT, CASE_HOUSING, CASE_LIP,
    CASE_METAL_HI, CASE_METAL_LO, CASE_PCB, CASE_SHEEN_HI, CASE_SHEEN_LO, CASE_SHEEN_MID,
    CASE_STRAP, CASE_TRIM, ERR, INFO, INK, OK, PRIMARY, SHADOW, WARN,
};

const MAX_CACHE_ENTRIES: usize = 6;

/// Complete semantic material palette resolved once from [`Theme`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DevicePalette {
    pub is_dark: bool,
    pub housing: Color,
    pub lip: Color,
    pub edge: Color,
    pub hi: Color,
    pub trim: Color,
    pub sheen_hi: Color,
    pub sheen_mid: Color,
    pub sheen_lo: Color,
    pub strap: Color,
    pub pcb: Color,
    pub contact: Color,
    pub metal_hi: Color,
    pub metal_lo: Color,
    pub glass: Color,
    pub ink: Color,
    pub shadow: Color,
    pub primary: Color,
    pub ok: Color,
    pub warn: Color,
    pub info: Color,
    pub err: Color,
}

impl DevicePalette {
    pub(crate) fn from_theme(theme: &Theme) -> Self {
        Self {
            is_dark: theme.resolve(CANVAS).r < 128,
            housing: theme.resolve(CASE_HOUSING),
            lip: theme.resolve(CASE_LIP),
            edge: theme.resolve(CASE_EDGE),
            hi: theme.resolve(CASE_HIGHLIGHT),
            trim: theme.resolve(CASE_TRIM),
            sheen_hi: theme.resolve(CASE_SHEEN_HI),
            sheen_mid: theme.resolve(CASE_SHEEN_MID),
            sheen_lo: theme.resolve(CASE_SHEEN_LO),
            strap: theme.resolve(CASE_STRAP),
            pcb: theme.resolve(CASE_PCB),
            contact: theme.resolve(CASE_CONTACT),
            metal_hi: theme.resolve(CASE_METAL_HI),
            metal_lo: theme.resolve(CASE_METAL_LO),
            glass: theme.resolve(CASE_GLASS),
            ink: theme.resolve(INK),
            shadow: theme.resolve(SHADOW),
            primary: theme.resolve(PRIMARY),
            ok: theme.resolve(OK),
            warn: theme.resolve(WARN),
            info: theme.resolve(INFO),
            err: theme.resolve(ERR),
        }
    }
}

/// Cached procedural hardware artwork sprite anchored to a logical screen size.
pub(crate) struct DeviceArtEntry {
    pub kind: StageFrameKind,
    pub ref_w: u16,
    pub ref_h: u16,
    pub dpr: u8,
    pub palette: DevicePalette,
    /// Logical padding around `(0, 0, ref_w, ref_h)` covered by `texture`.
    pub pad_l: f32,
    pub pad_t: f32,
    #[cfg(test)]
    pub pad_r: f32,
    #[cfg(test)]
    pub pad_b: f32,
    /// Logical dimensions (`ref_w + pad_l + pad_r`, `ref_h + pad_t + pad_b`).
    pub logical_w: f32,
    pub logical_h: f32,
    pub texture: Texture<'static>,
}

thread_local! {
    static DEVICE_ART_CACHE: RefCell<Vec<DeviceArtEntry>> = const { RefCell::new(Vec::new()) };
}

/// Cache lookup policy for [`with_device_art`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ArtCachePolicy {
    /// Require an exact `(kind, ref_w, ref_h, dpr, palette)` match, building once on miss.
    Exact,
    /// Reuse the most recent cached entry for `(kind, palette)` during active OS
    /// window drag-resizing (zero alloc/rebuild), building once only if none exists yet.
    ReuseIfCached,
    /// Reuse an existing cached entry for an outgoing dissolving device; never build on miss.
    ReuseOnly,
}

/// Borrow a cached hardware artwork entry for `kind` under [`ArtCachePolicy`].
pub(crate) fn with_device_art<R>(
    kind: StageFrameKind,
    ref_w: u16,
    ref_h: u16,
    dpr: u8,
    palette: DevicePalette,
    policy: ArtCachePolicy,
    f: impl FnOnce(&DeviceArtEntry) -> R,
) -> Option<R> {
    if !matches!(
        kind,
        StageFrameKind::Compact
            | StageFrameKind::Watch
            | StageFrameKind::Handheld
            | StageFrameKind::Bar
    ) {
        return None;
    }
    // Keep 1×/2× Retina devices at full native `dpr = 2`, while capping giant
    // `3×`/`4×` zoomed enclosures (>640px logical) to `dpr = 1` so texture
    // memory & blit bandwidth stay bounded (~3.5 MB instead of ~14.4 MB).
    let dpr = if ref_w.max(ref_h) > 640 {
        1
    } else {
        dpr.clamp(1, 2)
    };
    DEVICE_ART_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();

        // Exact match fast path (promotes to MRU tail).
        if let Some(pos) = cache.iter().position(|e| {
            e.kind == kind
                && e.ref_w == ref_w
                && e.ref_h == ref_h
                && e.dpr == dpr
                && e.palette == palette
        }) {
            let last = cache.len() - 1;
            if pos != last {
                let entry = cache.remove(pos);
                cache.push(entry);
            }
            return cache.last().map(f);
        }

        if policy != ArtCachePolicy::Exact {
            if let Some(pos) = cache
                .iter()
                .rposition(|e| e.kind == kind && e.palette == palette)
            {
                return cache.get(pos).map(f);
            }
            if policy == ArtCachePolicy::ReuseOnly {
                return None;
            }
        }

        let built = build_device_art(kind, ref_w, ref_h, dpr, palette)?;
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.remove(0);
        }
        cache.push(built);
        cache.last().map(f)
    })
}

/// Build a single procedural device artwork texture directly (also exposed to tests).
pub(crate) fn build_device_art(
    kind: StageFrameKind,
    ref_w: u16,
    ref_h: u16,
    dpr: u8,
    pal: DevicePalette,
) -> Option<DeviceArtEntry> {
    let vis_w = f32::from(ref_w.max(1));
    let vis_h = f32::from(ref_h.max(1));
    let dpr = dpr.clamp(1, 2);

    let (pad_l, pad_t, pad_r, pad_b) = art_padding(kind, vis_w, vis_h);
    let logical_w = (vis_w + pad_l + pad_r).ceil();
    let logical_h = (vis_h + pad_t + pad_b).ceil();
    let phys_w = ((logical_w * f32::from(dpr)).round() as u32).clamp(1, u16::MAX as u32) as u16;
    let phys_h = ((logical_h * f32::from(dpr)).round() as u32).clamp(1, u16::MAX as u32) as u16;

    let mut canvas = ArtCanvas::new(phys_w, phys_h, f32::from(dpr), pad_l, pad_t)?;
    match kind {
        StageFrameKind::Watch => paint_watch_art(&mut canvas, vis_w, vis_h, pal),
        StageFrameKind::Handheld => paint_handheld_art(&mut canvas, vis_w, vis_h, pal),
        StageFrameKind::Bar => paint_bar_art(&mut canvas, vis_w, vis_h, pal),
        StageFrameKind::Compact => paint_compact_art(&mut canvas, vis_w, vis_h, pal),
        StageFrameKind::Free | StageFrameKind::Custom => return None,
    }

    let texture = canvas.into_texture()?;
    Some(DeviceArtEntry {
        kind,
        ref_w,
        ref_h,
        dpr,
        palette: pal,
        pad_l,
        pad_t,
        #[cfg(test)]
        pad_r,
        #[cfg(test)]
        pad_b,
        logical_w,
        logical_h,
        texture,
    })
}

/// Tight logical bounding padding around `(0, 0, vis_w, vis_h)` for each device
/// artwork texture. Every value stays strictly within `ChassisGeometry::pad_*`.
fn art_padding(kind: StageFrameKind, vis_w: f32, vis_h: f32) -> (f32, f32, f32, f32) {
    match kind {
        StageFrameKind::Watch => {
            let s = (vis_w.min(vis_h) / 240.0).clamp(0.55, 1.25);
            let rim = (21.0 * s).round();
            let band_over = (64.0 * s).ceil();
            let crown_over = (14.0 * s).ceil();
            (
                rim + 4.0,
                rim + band_over,
                rim + crown_over,
                rim + band_over,
            )
        }
        StageFrameKind::Handheld => {
            let s = (vis_h / 240.0).clamp(0.55, 1.15);
            let side = (78.0 * s).round();
            let vert = (19.0 * s).round();
            let shoulder = (9.0 * s).ceil();
            (side + 4.0, vert + shoulder, side + 4.0, vert + 4.0)
        }
        StageFrameKind::Bar => {
            let s = (vis_h / 160.0).clamp(0.60, 1.15);
            let side = (32.0 * s).round();
            let vert = (15.0 * s).round();
            let top_btn = (8.0 * s).ceil();
            (side + 4.0, vert + top_btn, side + 4.0, vert + 4.0)
        }
        StageFrameKind::Compact => {
            let s = StageFrameKind::compact_scale(vis_w, vis_h);
            let side = (14.0 * s).round();
            let top = (16.0 * s).round();
            let bot = (54.0 * s).round();
            let usb_over = (9.0 * s).ceil();
            (side + 4.0, top + 4.0, side + 4.0, bot + usb_over)
        }
        StageFrameKind::Free | StageFrameKind::Custom => (2.0, 2.0, 2.0, 2.0),
    }
}

#[inline]
fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn mix_rgb(a: Color, b: Color, t: f32) -> (u8, u8, u8) {
    let t = t.clamp(0.0, 1.0);
    let r = lerp_f32(f32::from(a.r), f32::from(b.r), t)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = lerp_f32(f32::from(a.g), f32::from(b.g), t)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = lerp_f32(f32::from(a.b), f32::from(b.b), t)
        .round()
        .clamp(0.0, 255.0) as u8;
    (r, g, b)
}

#[inline]
fn mix_color(a: Color, b: Color, t: f32) -> Color {
    let (r, g, bl) = mix_rgb(a, b, t);
    Color::rgb(r, g, bl)
}

#[inline]
fn sdf_rounded_rect(px: f32, py: f32, cx: f32, cy: f32, hw: f32, hh: f32, r: f32) -> f32 {
    let r = r.min(hw).min(hh).max(0.0);
    let qx = (px - cx).abs() - (hw - r);
    let qy = (py - cy).abs() - (hh - r);
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

#[inline]
fn sdf_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = bax * bax + bay * bay;
    let h = if denom > 1e-6 {
        ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dx = pax - bax * h;
    let dy = pay - bay * h;
    (dx * dx + dy * dy).sqrt()
}

type StrokeSeg = ((f32, f32), (f32, f32));

#[derive(Clone, Copy)]
struct ArtRect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
}

impl ArtRect {
    const fn new(x: f32, y: f32, w: f32, h: f32, r: f32) -> Self {
        Self { x, y, w, h, r }
    }
}

#[derive(Clone, Copy)]
enum SkipInterior {
    None,
    /// Skip pixels strictly inside a circle `(cx, cy, radius)` per row.
    Circle(f32, f32, f32),
    /// Skip pixels strictly inside an axis-aligned rect `(x0, y0, x1, y1)` per row.
    Rect(f32, f32, f32, f32),
}

/// Straight-alpha RGBA8888 procedural surface accepting logical coordinates
/// anchored at the Guest screen's top-left corner `(0, 0)`.
struct ArtCanvas {
    w: i32,
    h: i32,
    dpr: f32,
    origin_x: f32,
    origin_y: f32,
    bytes: AlignedBytes,
}

impl ArtCanvas {
    fn new(w: u16, h: u16, dpr: f32, origin_x: f32, origin_y: f32) -> Option<Self> {
        let len = usize::from(w) * usize::from(h) * 4;
        let bytes = AlignedBytes::zeroed(len, 16)?;
        Some(Self {
            w: i32::from(w),
            h: i32::from(h),
            dpr,
            origin_x,
            origin_y,
            bytes,
        })
    }

    fn into_texture(self) -> Option<Texture<'static>> {
        let shared = SharedTexturePixels::new(self.bytes);
        Texture::from_shared_pixels(shared, self.w as u16, self.h as u16, ColorFormat::RGBA8888)
            .ok()
    }

    #[inline]
    fn to_phys_x(&self, lx: f32) -> f32 {
        (lx + self.origin_x) * self.dpr
    }

    #[inline]
    fn to_phys_y(&self, ly: f32) -> f32 {
        (ly + self.origin_y) * self.dpr
    }

    #[inline]
    fn bounds_for_logical(&self, x0: f32, y0: f32, x1: f32, y1: f32) -> (i32, i32, i32, i32) {
        let px0 = (self.to_phys_x(x0).floor() as i32 - 1).clamp(0, self.w);
        let py0 = (self.to_phys_y(y0).floor() as i32 - 1).clamp(0, self.h);
        let px1 = (self.to_phys_x(x1).ceil() as i32 + 1).clamp(0, self.w);
        let py1 = (self.to_phys_y(y1).ceil() as i32 + 1).clamp(0, self.h);
        (px0, py0, px1, py1)
    }

    #[inline]
    fn blend_over_px(&mut self, px: i32, py: i32, sr: u8, sg: u8, sb: u8, sa: u8) {
        if sa == 0 || px < 0 || py < 0 || px >= self.w || py >= self.h {
            return;
        }
        let idx = ((py * self.w + px) * 4) as usize;
        let slice = self.bytes.as_mut_slice();
        let da = slice[idx + 3];
        if sa == 255 || da == 0 {
            slice[idx] = sr;
            slice[idx + 1] = sg;
            slice[idx + 2] = sb;
            slice[idx + 3] = sa;
            return;
        }
        let sa_f = f32::from(sa) * (1.0 / 255.0);
        let da_f = f32::from(da) * (1.0 / 255.0);
        let inv_sa = 1.0 - sa_f;
        let out_a = sa_f + da_f * inv_sa;
        if out_a <= 1e-6 {
            slice[idx + 3] = 0;
            return;
        }
        let inv_out = 1.0 / out_a;
        slice[idx] =
            ((f32::from(sr) * sa_f + f32::from(slice[idx]) * da_f * inv_sa) * inv_out + 0.5) as u8;
        slice[idx + 1] = ((f32::from(sg) * sa_f + f32::from(slice[idx + 1]) * da_f * inv_sa)
            * inv_out
            + 0.5) as u8;
        slice[idx + 2] = ((f32::from(sb) * sa_f + f32::from(slice[idx + 2]) * da_f * inv_sa)
            * inv_out
            + 0.5) as u8;
        slice[idx + 3] = (out_a * 255.0 + 0.5).min(255.0) as u8;
    }

    /// Evaluate a custom logical-coordinate shader inside a tight logical bbox,
    /// skipping a known-empty interior shape in O(1) per row so high-zoom `4×`
    /// chassis builds stay O(perimeter) instead of O(area).
    fn paint_region_skip(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        skip: SkipInterior,
        mut shader: impl FnMut(f32, f32) -> (u8, u8, u8, u8),
    ) {
        let (px0, py0, px1, py1) = self.bounds_for_logical(x0, y0, x1, y1);
        for py in py0..py1 {
            let ly = (py as f32 + 0.5) / self.dpr - self.origin_y;
            let skip_x = match skip {
                SkipInterior::None => None,
                SkipInterior::Circle(cx, cy, sr) => {
                    let dy = ly - cy;
                    let rem = sr * sr - dy * dy;
                    if rem <= 0.0 {
                        None
                    } else {
                        let hx = rem.sqrt();
                        let sx0 = (self.to_phys_x(cx - hx).ceil() as i32).clamp(px0, px1);
                        let sx1 = (self.to_phys_x(cx + hx).floor() as i32).clamp(sx0, px1);
                        (sx1 > sx0).then_some((sx0, sx1))
                    }
                }
                SkipInterior::Rect(rx0, ry0, rx1, ry1) => {
                    if ly > ry0 && ly < ry1 {
                        let sx0 = (self.to_phys_x(rx0).ceil() as i32).clamp(px0, px1);
                        let sx1 = (self.to_phys_x(rx1).floor() as i32).clamp(sx0, px1);
                        (sx1 > sx0).then_some((sx0, sx1))
                    } else {
                        None
                    }
                }
            };
            match skip_x {
                Some((sx0, sx1)) => {
                    for px in px0..sx0 {
                        let lx = (px as f32 + 0.5) / self.dpr - self.origin_x;
                        let (r, g, b, a) = shader(lx, ly);
                        if a > 0 {
                            self.blend_over_px(px, py, r, g, b, a);
                        }
                    }
                    for px in sx1..px1 {
                        let lx = (px as f32 + 0.5) / self.dpr - self.origin_x;
                        let (r, g, b, a) = shader(lx, ly);
                        if a > 0 {
                            self.blend_over_px(px, py, r, g, b, a);
                        }
                    }
                }
                None => {
                    for px in px0..px1 {
                        let lx = (px as f32 + 0.5) / self.dpr - self.origin_x;
                        let (r, g, b, a) = shader(lx, ly);
                        if a > 0 {
                            self.blend_over_px(px, py, r, g, b, a);
                        }
                    }
                }
            }
        }
    }

    /// Evaluate a custom logical-coordinate shader inside a tight logical bbox.
    fn paint_region(
        &mut self,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        shader: impl FnMut(f32, f32) -> (u8, u8, u8, u8),
    ) {
        self.paint_region_skip(x0, y0, x1, y1, SkipInterior::None, shader);
    }

    /// AA capsule segment in logical coordinates.
    fn draw_capsule(
        &mut self,
        a: (f32, f32),
        b: (f32, f32),
        radius: f32,
        color: Color,
        alpha: f32,
    ) {
        let (ax, ay) = a;
        let (bx, by) = b;
        let pad = radius + 1.5;
        let x0 = ax.min(bx) - pad;
        let y0 = ay.min(by) - pad;
        let x1 = ax.max(bx) + pad;
        let y1 = ay.max(by) + pad;
        let aa = 0.7 / self.dpr;
        self.paint_region(x0, y0, x1, y1, |lx, ly| {
            let d = sdf_segment(lx, ly, ax, ay, bx, by) - radius;
            let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
            let a = (cov * alpha * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (color.r, color.g, color.b, a)
        });
    }

    /// Subtle 150° brushed-chassis perimeter sheen overlay (excluding screen cutout).
    fn draw_chassis_sheen(&mut self, outer: ArtRect, inner: ArtRect, pal: DevicePalette) {
        let cx = outer.x + outer.w * 0.5;
        let cy = outer.y + outer.h * 0.5;
        let hw = outer.w * 0.5;
        let hh = outer.h * 0.5;
        let icx = inner.x + inner.w * 0.5;
        let icy = inner.y + inner.h * 0.5;
        let ihw = inner.w * 0.5;
        let ihh = inner.h * 0.5;
        let aa = 0.7 / self.dpr;
        let inv_diag = 1.0 / (outer.w * 0.866 + outer.h * 0.5).max(1.0);
        let hi_strength = if pal.is_dark { 0.14 } else { 0.28 };
        let lo_strength = if pal.is_dark { 0.24 } else { 0.14 };

        let safe = inner.r + aa + 1.0;
        let skip = if inner.w > safe * 2.0 && inner.h > safe * 2.0 {
            SkipInterior::Rect(
                inner.x + safe,
                inner.y + safe,
                inner.x + inner.w - safe,
                inner.y + inner.h - safe,
            )
        } else {
            SkipInterior::None
        };
        self.paint_region_skip(
            outer.x,
            outer.y,
            outer.x + outer.w,
            outer.y + outer.h,
            skip,
            |lx, ly| {
                let d_in = sdf_rounded_rect(lx, ly, icx, icy, ihw, ihh, inner.r);
                if d_in < -aa {
                    return (0, 0, 0, 0);
                }
                let d_out = sdf_rounded_rect(lx, ly, cx, cy, hw, hh, outer.r);
                if d_out > aa {
                    return (0, 0, 0, 0);
                }
                let cov_out = ((aa - d_out) / (2.0 * aa)).clamp(0.0, 1.0);
                let cov_in = ((d_in + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                let cov = cov_out * cov_in;
                if cov <= 0.0 {
                    return (0, 0, 0, 0);
                }
                let t =
                    (((lx - outer.x) * 0.866 + (ly - outer.y) * 0.5) * inv_diag).clamp(0.0, 1.0);
                if t < 0.46 {
                    let k = (1.0 - t / 0.46) * hi_strength;
                    let a = (k * cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    (pal.hi.r, pal.hi.g, pal.hi.b, a)
                } else {
                    let k = ((t - 0.46) / 0.54) * lo_strength;
                    let a = (k * cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                    (pal.edge.r, pal.edge.g, pal.edge.b, a)
                }
            },
        );
    }

    /// Soft pill-shaped luminous LED with smooth Gaussian halo.
    fn draw_led_bar(&mut self, bar: ArtRect, glow_r: f32, glow_color: Color, core_color: Color) {
        let cx = bar.x + bar.w * 0.5;
        let cy = bar.y + bar.h * 0.5;
        let hw = bar.w * 0.5;
        let hh = bar.h * 0.5;
        let r = hh.min(hw);
        let aa = 0.65 / self.dpr;
        self.paint_region(
            bar.x - glow_r,
            bar.y - glow_r,
            bar.x + bar.w + glow_r,
            bar.y + bar.h + glow_r,
            |lx, ly| {
                let d = sdf_rounded_rect(lx, ly, cx, cy, hw, hh, r);
                if d <= aa {
                    let core_cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
                    let (cr, cg, cb) = mix_rgb(glow_color, core_color, core_cov);
                    let a = (lerp_f32(0.75, 1.0, core_cov) * 255.0).round() as u8;
                    return (cr, cg, cb, a);
                }
                if d >= glow_r {
                    return (0, 0, 0, 0);
                }
                let falloff = (-(d / (glow_r * 0.46)).powi(2)).exp();
                let a = (falloff * 0.68 * 255.0).round().clamp(0.0, 255.0) as u8;
                (glow_color.r, glow_color.g, glow_color.b, a)
            },
        );
    }

    /// Minimalist crisp vector stroke glyph (`X`, `Y`, `A`, `B`, `M`, `C`, `U`)
    /// drawn with AA capsules inside `center ± half`.
    fn draw_mini_glyph(
        &mut self,
        ch: char,
        center: (f32, f32),
        half: (f32, f32),
        stroke_r: f32,
        color: Color,
        alpha: f32,
    ) {
        let (cx, cy) = center;
        let (hw, hh) = half;
        let segs: &[StrokeSeg] = match ch {
            'X' => &[((-1.0, -1.0), (1.0, 1.0)), ((1.0, -1.0), (-1.0, 1.0))],
            'Y' => &[
                ((-1.0, -1.0), (0.0, 0.05)),
                ((1.0, -1.0), (0.0, 0.05)),
                ((0.0, 0.05), (0.0, 1.0)),
            ],
            'A' => &[
                ((-1.0, 1.0), (0.0, -1.0)),
                ((0.0, -1.0), (1.0, 1.0)),
                ((-0.6, 0.25), (0.6, 0.25)),
            ],
            'B' => &[
                ((-0.85, -1.0), (-0.85, 1.0)),
                ((-0.85, -1.0), (0.55, -1.0)),
                ((0.55, -1.0), (0.85, -0.55)),
                ((0.85, -0.55), (0.55, -0.05)),
                ((-0.85, -0.05), (0.65, -0.05)),
                ((0.65, -0.05), (0.95, 0.45)),
                ((0.95, 0.45), (0.60, 1.0)),
                ((-0.85, 1.0), (0.60, 1.0)),
            ],
            'M' => &[
                ((-1.0, 1.0), (-1.0, -1.0)),
                ((-1.0, -1.0), (0.0, 0.35)),
                ((0.0, 0.35), (1.0, -1.0)),
                ((1.0, -1.0), (1.0, 1.0)),
            ],
            'C' => &[
                ((0.9, -0.75), (0.3, -1.0)),
                ((0.3, -1.0), (-0.5, -0.95)),
                ((-0.5, -0.95), (-0.95, -0.35)),
                ((-0.95, -0.35), (-0.95, 0.35)),
                ((-0.95, 0.35), (-0.5, 0.95)),
                ((-0.5, 0.95), (0.3, 1.0)),
                ((0.3, 1.0), (0.9, 0.75)),
            ],
            'U' => &[
                ((-0.9, -1.0), (-0.9, 0.45)),
                ((-0.9, 0.45), (-0.45, 1.0)),
                ((-0.45, 1.0), (0.45, 1.0)),
                ((0.45, 1.0), (0.9, 0.45)),
                ((0.9, 0.45), (0.9, -1.0)),
            ],
            _ => &[],
        };
        for &((x0, y0), (x1, y1)) in segs {
            self.draw_capsule(
                (cx + x0 * hw, cy + y0 * hh),
                (cx + x1 * hw, cy + y1 * hh),
                stroke_r,
                color,
                alpha,
            );
        }
    }
}

/// Paint Watch fittings: tapered ribbed alpha-faded straps, 3D knurled crown,
/// 21°-tilted lower pusher, 135° brushed metallic bezel ring, and 60 radial ticks.
fn paint_watch_art(canvas: &mut ArtCanvas, vis_w: f32, vis_h: f32, pal: DevicePalette) {
    let d = vis_w.min(vis_h);
    let s = (d / 240.0).clamp(0.55, 1.25);
    let cx = vis_w * 0.5;
    let cy = vis_h * 0.5;
    let screen_r = d * 0.5;
    let rim = (21.0 * s).round();
    let ring_w = (5.0 * s).round().max(3.0);
    let outer_r = screen_r + rim;
    let glass_r = screen_r + ring_w;
    let aa = 0.7 / canvas.dpr;

    // 1. Upper and lower tapered ribbed elastomer straps with smooth outer fade.
    // `band_tuck` must exceed the circle sagitta `(1 - sqrt(1 - 0.52^2)) * outer_r`
    // (~0.146 * outer_r) so the strap always tucks seamlessly behind the curved
    // bezel at every scale (1× through 6×) with zero horizontal gap.
    let band_half_base = outer_r * 0.52;
    let band_half_tip = band_half_base * 0.84;
    let band_over = 62.0 * s;
    let band_tuck = (outer_r * 0.20).max(26.0 * s);
    let strap_base = mix_color(
        pal.strap,
        pal.sheen_hi,
        if pal.is_dark { 0.28 } else { 0.36 },
    );
    let rib_pitch = (3.0 * s).max(2.2);

    for sign in [-1.0f32, 1.0f32] {
        let tip_y = cy + sign * (outer_r + band_over);
        let pole_y = cy + sign * outer_r;
        let root_y = cy + sign * (outer_r - band_tuck);
        let y_min = tip_y.min(root_y);
        let y_max = tip_y.max(root_y);
        canvas.paint_region_skip(
            cx - band_half_base - 2.0,
            y_min,
            cx + band_half_base + 2.0,
            y_max,
            SkipInterior::Circle(cx, cy, (outer_r - 1.5).max(0.0)),
            |lx, ly| {
                let r_case = ((lx - cx).powi(2) + (ly - cy).powi(2)).sqrt();
                if r_case < outer_r - 1.0 {
                    return (0, 0, 0, 0);
                }
                // Continuous straight taper from outer tip all the way under the bezel
                // (zero knee at `pole_y`), while fade stays anchored to visible overhang.
                let t_taper = ((ly - tip_y) / (root_y - tip_y)).clamp(0.0, 1.0);
                let t_vis = ((ly - tip_y) / (pole_y - tip_y)).clamp(0.0, 1.0);
                let hw = lerp_f32(band_half_tip, band_half_base, t_taper);
                let dx = (lx - cx).abs();
                let edge_cov = ((hw - dx + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                if edge_cov <= 0.0 {
                    return (0, 0, 0, 0);
                }

                // Vertical alpha fade mask matching Web `linear-gradient(transparent, #000 57%)`.
                let fade = smoothstep(0.0, 0.72, t_vis);
                if fade <= 0.004 {
                    return (0, 0, 0, 0);
                }

                // Micro vertical ribs + cylindrical side shading + bezel overhang cast shadow.
                let rib_phase = (lx - (cx - band_half_base)).rem_euclid(rib_pitch) / rib_pitch;
                let rib_groove = if rib_phase < 0.36 { 1.0 } else { 0.0 };
                let u = (dx / hw.max(1.0)).clamp(0.0, 1.0);
                let side_dark = smoothstep(0.76, 1.0, u) * 0.28;
                let side_sheen = (1.0 - ((u - 0.80).abs() / 0.14).clamp(0.0, 1.0)) * 0.10;
                let case_shadow = (1.0 - smoothstep(0.0, 9.0 * s, r_case - outer_r)) * 0.36;

                let mut col = strap_base;
                if rib_groove > 0.0 {
                    col = mix_color(col, pal.edge, if pal.is_dark { 0.24 } else { 0.14 });
                }
                if side_sheen > 0.0 {
                    col = mix_color(col, pal.hi, side_sheen);
                }
                if side_dark + case_shadow > 0.0 {
                    col = mix_color(col, pal.shadow, (side_dark + case_shadow).min(0.65));
                }

                let a = (edge_cov * fade * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                (col.r, col.g, col.b, a)
            },
        );
    }

    // 2. Right 3D knurled crown (3 o'clock) emerging behind outer bezel.
    let crown_w = 15.0 * s;
    let crown_h = 46.0 * s;
    let crown_x0 = cx + outer_r - 7.0 * s;
    let crown_cx = crown_x0 + crown_w * 0.5;
    let crown_cy = cy;
    paint_knurled_cylinder(
        canvas,
        crown_cx,
        crown_cy,
        crown_w * 0.5,
        crown_h * 0.5,
        4.0 * s,
        0.0,
        cx,
        cy,
        outer_r,
        s,
        pal,
    );

    // 3. Lower 21°-tilted knurled pusher (~4 o'clock).
    let pusher_angle = 21.0_f32.to_radians();
    let pusher_r = outer_r + 1.8 * s;
    let pusher_cx = cx + pusher_r * pusher_angle.cos();
    let pusher_cy = cy + pusher_r * pusher_angle.sin();
    paint_knurled_cylinder(
        canvas,
        pusher_cx,
        pusher_cy,
        6.0 * s,
        14.0 * s,
        3.5 * s,
        pusher_angle,
        cx,
        cy,
        outer_r,
        s,
        pal,
    );

    // 4. 135° brushed metallic circular bezel ring with directional catchlight.
    let inv_diam = 1.0 / (2.0 * outer_r).max(1.0);
    canvas.paint_region_skip(
        cx - outer_r - 2.0,
        cy - outer_r - 2.0,
        cx + outer_r + 2.0,
        cy + outer_r + 2.0,
        SkipInterior::Circle(cx, cy, (glass_r - aa - 1.0).max(0.0)),
        |lx, ly| {
            let dx = lx - cx;
            let dy = ly - cy;
            let r = (dx * dx + dy * dy).sqrt();
            if r > outer_r + aa || r < glass_r - aa {
                return (0, 0, 0, 0);
            }
            let cov_out = ((outer_r - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let cov_in = ((r - glass_r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let cov = cov_out * cov_in;
            if cov <= 0.0 {
                return (0, 0, 0, 0);
            }

            // 135° directional brushed aluminum gradient (sheen_hi -> sheen_mid -> sheen_lo).
            let grad_t = (((dx + dy) * inv_diam) * 0.72 + 0.5).clamp(0.0, 1.0);
            let mut col = if grad_t < 0.55 {
                mix_color(pal.sheen_hi, pal.sheen_mid, grad_t / 0.55)
            } else {
                mix_color(pal.sheen_mid, pal.sheen_lo, (grad_t - 0.55) / 0.45)
            };

            // Subtle radial satin brushing micro-variation along bezel angle.
            let dir = (-dx - dy) * inv_diam;
            let outer_dist = outer_r - r;
            let inner_dist = r - glass_r;

            // Crisp outer chamfer edge & top-left specular bevel.
            if outer_dist < 1.0 {
                col = mix_color(col, pal.edge, 0.85);
            } else if outer_dist < 2.6 * s {
                let rim_t = 1.0 - ((outer_dist - 1.0) / (1.6 * s)).clamp(0.0, 1.0);
                if dir > 0.0 {
                    let boost = dir * rim_t * if pal.is_dark { 0.48 } else { 0.78 };
                    col = mix_color(col, pal.hi, boost.min(0.85));
                } else {
                    let shade = (-dir) * rim_t * if pal.is_dark { 0.48 } else { 0.30 };
                    col = mix_color(col, pal.edge, shade.min(0.60));
                }
            }

            // Subtle inner recessed step bevel meeting the `#06080b` glass ring.
            if inner_dist < 1.2 {
                col = mix_color(col, pal.edge, if pal.is_dark { 0.65 } else { 0.42 });
            } else if inner_dist < 2.4 {
                let lip_t = 1.0 - ((inner_dist - 1.2) / 1.2).clamp(0.0, 1.0);
                if dir < 0.0 {
                    col = mix_color(col, pal.hi, (-dir) * lip_t * 0.32);
                }
            }

            let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );

    // 5. 60 precision radial dial index ticks (12 hour + 48 minute, cardinals emphasized).
    let tick_outer = outer_r - 5.2 * s;
    for i in 0..60u32 {
        let theta = (i as f32) * (core::f32::consts::TAU / 60.0) - core::f32::consts::FRAC_PI_2;
        let is_cardinal = i % 15 == 0;
        let is_hour = i % 5 == 0;
        let tick_len = if is_cardinal {
            5.2 * s
        } else if is_hour {
            4.2 * s
        } else {
            2.6 * s
        };
        let tick_r = if is_cardinal {
            1.05 * s
        } else if is_hour {
            0.80 * s
        } else {
            0.46 * s
        };
        let tick_alpha = if is_cardinal {
            0.84
        } else if is_hour {
            0.62
        } else {
            0.28
        };
        let (sin_t, cos_t) = theta.sin_cos();
        let r0 = tick_outer - tick_len;
        canvas.draw_capsule(
            (cx + r0 * cos_t, cy + r0 * sin_t),
            (cx + tick_outer * cos_t, cy + tick_outer * sin_t),
            tick_r.max(0.38),
            pal.ink,
            tick_alpha,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_knurled_cylinder(
    canvas: &mut ArtCanvas,
    cx: f32,
    cy: f32,
    hw: f32,
    hh: f32,
    radius: f32,
    angle: f32,
    case_cx: f32,
    case_cy: f32,
    outer_r: f32,
    s: f32,
    pal: DevicePalette,
) {
    let (sin_a, cos_a) = angle.sin_cos();
    let reach = (hw.hypot(hh) + 5.0 * s).ceil();
    let aa = 0.7 / canvas.dpr;
    let knurl_pitch = (3.0 * s).max(2.2);

    canvas.paint_region(cx - reach, cy - reach, cx + reach, cy + reach, |lx, ly| {
        let r_case = ((lx - case_cx).powi(2) + (ly - case_cy).powi(2)).sqrt();
        if r_case < outer_r - 2.0 {
            return (0, 0, 0, 0);
        }
        let dx = lx - cx;
        let dy = ly - cy;
        let rx = dx * cos_a + dy * sin_a;
        let ry = -dx * sin_a + dy * cos_a;
        let d = sdf_rounded_rect(rx, ry, 0.0, 0.0, hw, hh, radius);

        // Subtle drop shadow cast around crown/pusher.
        if d > aa {
            let s_dx = rx;
            let s_dy = ry - 1.5 * s;
            let sd = sdf_rounded_rect(s_dx, s_dy, 0.0, 0.0, hw, hh, radius);
            if sd < 3.5 * s {
                let sh = (1.0 - (sd / (3.5 * s)).clamp(0.0, 1.0)).powi(2)
                    * if pal.is_dark { 0.45 } else { 0.22 };
                let a = (sh * 255.0 + 0.5) as u8;
                return (pal.shadow.r, pal.shadow.g, pal.shadow.b, a);
            }
            return (0, 0, 0, 0);
        }

        let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
        // Vertical cylindrical metallic sheen (brighter at upper third, deeper at bottom).
        let v = ((ry / hh.max(1.0)) * 0.5 + 0.5).clamp(0.0, 1.0);
        let cyl = if v < 0.30 {
            mix_color(pal.metal_lo, pal.metal_hi, v / 0.30)
        } else {
            mix_color(pal.metal_hi, pal.metal_lo, (v - 0.30) / 0.70)
        };
        let mut col = cyl;

        // Fine horizontal knurling grooves.
        let k_phase = (ry + hh).rem_euclid(knurl_pitch) / knurl_pitch;
        if k_phase < 0.34 {
            col = mix_color(col, pal.edge, if pal.is_dark { 0.38 } else { 0.24 });
        } else if k_phase < 0.52 {
            col = mix_color(col, pal.hi, 0.18);
        }

        // Crisp dark edge contour & slight right-tip falloff.
        if d > -1.0 {
            col = mix_color(col, pal.edge, 0.72);
        } else if rx > hw - 2.5 * s {
            col = mix_color(col, pal.edge, 0.18);
        }
        if r_case < outer_r + 2.2 * s {
            let tuck = 1.0 - ((r_case - (outer_r - 2.0)) / (4.2 * s)).clamp(0.0, 1.0);
            col = mix_color(col, pal.shadow, tuck * 0.36);
        }

        let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        (col.r, col.g, col.b, a)
    });
}

/// Paint Handheld fittings: top L/R shoulder triggers, 150° perimeter sheen,
/// sculpted 3D cross D-pad, 4 glossy ABXY buttons with glyphs, dual 3D concave
/// thumbsticks, and ±15° angled acoustic speaker grilles.
fn paint_handheld_art(canvas: &mut ArtCanvas, vis_w: f32, vis_h: f32, pal: DevicePalette) {
    let s = (vis_h / 240.0).clamp(0.55, 1.15);
    let side = (78.0 * s).round();
    let vert = (19.0 * s).round();
    let shell_x = -side;
    let shell_y = -vert;
    let shell_w = vis_w + side * 2.0;
    let shell_h = vis_h + vert * 2.0;
    let shell_r = (39.0 * s).round();
    let ring_w = (7.0 * s).round().max(4.0);
    let screen_r = (5.0 * s).round();
    let aa = 0.7 / canvas.dpr;

    // 1. Top L / R shoulder triggers.
    let sh_w = 46.0 * s;
    let sh_h = 6.0 * s;
    for sx in [shell_x + 34.0 * s, shell_x + shell_w - 34.0 * s - sh_w] {
        paint_top_hardware_button(
            canvas,
            sx,
            shell_y - sh_h + 1.5,
            sh_w,
            sh_h,
            4.5 * s,
            shell_y,
            pal,
        );
    }

    // 2. Subtle 150° brushed-aluminum perimeter sheen around the screen.
    canvas.draw_chassis_sheen(
        ArtRect::new(shell_x, shell_y, shell_w, shell_h, shell_r),
        ArtRect::new(
            -ring_w,
            -ring_w,
            vis_w + ring_w * 2.0,
            vis_h + ring_w * 2.0,
            screen_r + ring_w,
        ),
        pal,
    );

    let left_cx = shell_x + side * 0.5;
    let right_cx = shell_x + shell_w - side * 0.5;
    let ctrl_cy = shell_y + shell_h * 0.275;
    let stick_cy = shell_y + shell_h * 0.645;
    let grille_cy = shell_y + shell_h - 28.0 * s;

    // 3. Left sculpted 3D cross D-pad.
    let arm_h = 25.0 * s;
    let arm_w = 9.0 * s;
    let dpad_r = 2.4 * s;
    let dpad_hi = if pal.is_dark {
        mix_color(pal.sheen_mid, pal.trim, 0.35)
    } else {
        mix_color(pal.trim, pal.glass, 0.28)
    };
    let dpad_lo = if pal.is_dark {
        mix_color(pal.trim, pal.edge, 0.65)
    } else {
        mix_color(pal.trim, pal.glass, 0.78)
    };
    let dpad_edge = if pal.is_dark { pal.edge } else { pal.glass };
    let dpad_ridge = if pal.is_dark {
        mix_color(pal.sheen_hi, pal.ink, 0.30)
    } else {
        mix_color(pal.metal_lo, pal.hi, 0.25)
    };

    canvas.paint_region(
        left_cx - arm_h - 4.0 * s,
        ctrl_cy - arm_h - 3.0 * s,
        left_cx + arm_h + 4.0 * s,
        ctrl_cy + arm_h + 5.0 * s,
        |lx, ly| {
            let dx = lx - left_cx;
            let dy = ly - ctrl_cy;
            let cross = |x: f32, y: f32| -> f32 {
                let dv = sdf_rounded_rect(x, y, 0.0, 0.0, arm_w, arm_h, dpad_r);
                let dh = sdf_rounded_rect(x, y, 0.0, 0.0, arm_h, arm_w, dpad_r);
                dv.min(dh)
            };
            let d = cross(dx, dy);
            if d > aa {
                let sd = cross(dx, dy - 2.2 * s);
                if sd < 3.5 * s {
                    let sh = (1.0 - (sd / (3.5 * s)).clamp(0.0, 1.0)).powi(2)
                        * if pal.is_dark { 0.62 } else { 0.26 };
                    let a = (sh * 255.0 + 0.5) as u8;
                    return (pal.shadow.r, pal.shadow.g, pal.shadow.b, a);
                }
                return (0, 0, 0, 0);
            }
            let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
            let gt = (((dx + dy) / (arm_h * 2.0)) * 0.7 + 0.5).clamp(0.0, 1.0);
            let mut col = mix_color(dpad_hi, dpad_lo, gt);

            // Concave circular thumb pivot well in the center of the D-pad.
            let cr = dx.hypot(dy);
            if cr < 6.5 * s {
                let bowl = 1.0 - smoothstep(1.0 * s, 6.5 * s, cr);
                col = mix_color(col, dpad_edge, bowl * 0.55);
            }

            // Crisp bevel highlight along top-left & dark border.
            if d > -1.0 {
                col = mix_color(col, dpad_edge, 0.78);
            } else if d > -2.2 * s && (dx + dy) < 0.0 {
                col = mix_color(col, pal.hi, 0.22);
            }
            let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );
    // 4 tactile directional ridges on the D-pad arms.
    let ridge_r = (0.9 * s).max(0.65);
    let ridge_in = 13.0 * s;
    let ridge_out = 19.5 * s;
    for &(a, b) in &[
        (
            (left_cx, ctrl_cy - ridge_out),
            (left_cx, ctrl_cy - ridge_in),
        ),
        (
            (left_cx, ctrl_cy + ridge_in),
            (left_cx, ctrl_cy + ridge_out),
        ),
        (
            (left_cx - ridge_out, ctrl_cy),
            (left_cx - ridge_in, ctrl_cy),
        ),
        (
            (left_cx + ridge_in, ctrl_cy),
            (left_cx + ridge_out, ctrl_cy),
        ),
    ] {
        canvas.draw_capsule(a, b, ridge_r, dpad_ridge, 0.78);
    }

    // 4. Right 4 glossy circular ABXY diamond buttons with semantic accents.
    let btn_r = 9.5 * s;
    let spread = 17.5 * s;
    let btns = [
        ('X', 0.0, -spread, mix_color(pal.primary, pal.hi, 0.36)),
        ('Y', -spread, 0.0, mix_color(pal.ok, pal.hi, 0.34)),
        ('A', spread, 0.0, mix_color(pal.err, pal.hi, 0.32)),
        ('B', 0.0, spread, mix_color(pal.warn, pal.hi, 0.38)),
    ];
    for (ch, ox, oy, accent) in btns {
        let bx = right_cx + ox;
        let by = ctrl_cy + oy;
        let sock_r = btn_r + 1.6 * s;
        canvas.paint_region(
            bx - sock_r - 2.0,
            by - sock_r - 2.0,
            bx + sock_r + 2.0,
            by + sock_r + 3.5 * s,
            |lx, ly| {
                let dx = lx - bx;
                let dy = ly - by;
                let r = dx.hypot(dy);
                if r > sock_r + aa {
                    let sr = dx.hypot(dy - 1.6 * s);
                    if sr < sock_r + 2.5 * s {
                        let sh = (1.0 - ((sr - sock_r).max(0.0) / (2.5 * s)).clamp(0.0, 1.0))
                            .powi(2)
                            * if pal.is_dark { 0.45 } else { 0.22 };
                        let a = (sh * 255.0 + 0.5) as u8;
                        return (pal.shadow.r, pal.shadow.g, pal.shadow.b, a);
                    }
                    return (0, 0, 0, 0);
                }
                if r > btn_r {
                    let cov = ((sock_r - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                    let a = (cov * 235.0 + 0.5).clamp(0.0, 255.0) as u8;
                    return (dpad_edge.r, dpad_edge.g, dpad_edge.b, a);
                }
                let cov = ((btn_r - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                let gt = (((dx + dy) / (btn_r * 2.0)) * 0.72 + 0.5).clamp(0.0, 1.0);
                let mut col = mix_color(dpad_hi, dpad_lo, gt);
                // Top-left glossy specular rim inside the cap.
                if r > btn_r - 1.8 * s && (dx + dy) < 0.0 {
                    let spec = ((-dx - dy) / (btn_r * 1.4)).clamp(0.0, 1.0);
                    col = mix_color(col, pal.hi, spec * 0.34);
                }
                let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                (col.r, col.g, col.b, a)
            },
        );
        canvas.draw_mini_glyph(
            ch,
            (bx, by),
            (3.1 * s, 3.6 * s),
            (0.72 * s).max(0.55),
            accent,
            0.94,
        );
    }

    // 5. Dual 3D concave concentric analog thumbsticks.
    let stick_r = 19.5 * s;
    let well_r = stick_r + 4.2 * s;
    for sx in [left_cx, right_cx] {
        canvas.paint_region(
            sx - well_r - 3.0,
            stick_cy - well_r - 3.0,
            sx + well_r + 3.0,
            stick_cy + well_r + 6.0 * s,
            |lx, ly| {
                let dx = lx - sx;
                let dy = ly - stick_cy;
                let r = dx.hypot(dy);
                if r > well_r + 1.2 * s + aa {
                    return (0, 0, 0, 0);
                }
                // Outer gimbal well catchlight lip.
                if r > well_r {
                    let cov = ((well_r + 1.2 * s - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                    let catch_ = ((dx + dy) / (well_r * 1.5)).clamp(0.0, 1.0);
                    let a = (cov * (0.08 + catch_ * 0.24) * 255.0 + 0.5) as u8;
                    return (pal.hi.r, pal.hi.g, pal.hi.b, a);
                }
                // Dark gimbal collar + cast thumbstick shadow.
                if r > stick_r {
                    let cov = ((well_r - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                    let sh_r = dx.hypot(dy - 2.6 * s);
                    let drop = if sh_r < stick_r + 2.8 * s { 0.42 } else { 0.0 };
                    let col = mix_color(dpad_lo, pal.glass, 0.35 + drop);
                    let a = (cov * 245.0 + 0.5).clamp(0.0, 255.0) as u8;
                    return (col.r, col.g, col.b, a);
                }
                let cov = ((stick_r - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                let norm_r = r / stick_r;
                let dir = (-dx - dy) / (stick_r * 1.42);
                let mut col = if norm_r > 0.66 {
                    // Raised outer rubber thumb grip torus.
                    let ring_t = ((norm_r - 0.66) / 0.34).clamp(0.0, 1.0);
                    let peak = 1.0 - (ring_t - 0.45).abs() * 1.8;
                    let base = mix_color(dpad_lo, dpad_hi, (peak * 0.78).clamp(0.0, 0.85));
                    if dir > 0.0 {
                        mix_color(base, pal.hi, dir * 0.24)
                    } else {
                        mix_color(base, dpad_edge, (-dir) * 0.45)
                    }
                } else {
                    // Concave inner thumb dish with subtle specular spot at (45%, 40%).
                    let dish_d = ((dx + 0.14 * stick_r).hypot(dy + 0.20 * stick_r) / stick_r)
                        .clamp(0.0, 1.0);
                    let base = mix_color(dpad_hi, dpad_edge, smoothstep(0.0, 0.72, dish_d) * 0.82);
                    if norm_r > 0.58 {
                        mix_color(base, dpad_edge, 0.45)
                    } else {
                        base
                    }
                };
                if r > stick_r - 1.1 {
                    col = mix_color(col, dpad_edge, 0.75);
                }
                let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                (col.r, col.g, col.b, a)
            },
        );
    }

    // 6. Left & right ±15° slanted acoustic speaker grille slits.
    let slit_tan = 15.0_f32.to_radians().tan();
    let slit_hw = 1.45 * s;
    let slit_hh = 5.8 * s;
    let slit_pitch = 6.0 * s;
    for &(gx_center, skew_sign) in &[(left_cx, 1.0f32), (right_cx, -1.0f32)] {
        for idx in 0..4 {
            let ox = (idx as f32 - 1.5) * slit_pitch;
            let scx = gx_center + ox;
            let scy = grille_cy + ox * slit_tan * skew_sign;
            canvas.paint_region(
                scx - slit_hw - 2.0,
                scy - slit_hh - 3.0,
                scx + slit_hw + 2.0,
                scy + slit_hh + 3.0,
                |lx, ly| {
                    let dx = lx - scx;
                    let dy = (ly - scy) - dx * slit_tan * skew_sign;
                    let d = sdf_rounded_rect(dx, dy, 0.0, 0.0, slit_hw, slit_hh, slit_hw);
                    if d <= aa {
                        let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
                        let col = mix_color(pal.trim, pal.edge, 0.65);
                        let a = (cov * 235.0 + 0.5).clamp(0.0, 255.0) as u8;
                        return (col.r, col.g, col.b, a);
                    }
                    // Faint bottom highlight glint under each acoustic slot.
                    let hd = sdf_rounded_rect(dx, dy - 1.0, 0.0, 0.0, slit_hw, slit_hh, slit_hw);
                    if hd <= aa && dy > 0.0 {
                        let cov = ((aa - hd) / (2.0 * aa)).clamp(0.0, 1.0);
                        let a = (cov * 44.0 + 0.5) as u8;
                        return (pal.hi.r, pal.hi.g, pal.hi.b, a);
                    }
                    (0, 0, 0, 0)
                },
            );
        }
    }
}

/// Paint Wide Bar fittings: top metallic rocker & power buttons, signature
/// double-bevel brushed frame, softly alpha-faded dot-matrix acoustic grilles,
/// and bottom-right glowing ice-blue status LED bar.
fn paint_bar_art(canvas: &mut ArtCanvas, vis_w: f32, vis_h: f32, pal: DevicePalette) {
    let s = (vis_h / 160.0).clamp(0.60, 1.15);
    let side = (32.0 * s).round();
    let vert = (15.0 * s).round();
    let shell_x = -side;
    let shell_y = -vert;
    let shell_w = vis_w + side * 2.0;
    let shell_h = vis_h + vert * 2.0;
    let shell_r = (25.0 * s).round();
    let ring_w = (5.0 * s).round().max(3.0);
    let screen_r = (9.0 * s).round();
    let aa = 0.7 / canvas.dpr;

    // 1. Top right metallic volume rocker & power button.
    let btn_h = 5.0 * s;
    let rocker_w = 48.0 * s;
    let power_w = 24.0 * s;
    paint_top_hardware_button(
        canvas,
        shell_x + shell_w - 83.0 * s - rocker_w,
        shell_y - btn_h + 1.2,
        rocker_w,
        btn_h,
        3.5 * s,
        shell_y,
        pal,
    );
    paint_top_hardware_button(
        canvas,
        shell_x + shell_w - 40.0 * s - power_w,
        shell_y - btn_h + 1.2,
        power_w,
        btn_h,
        3.5 * s,
        shell_y,
        pal,
    );

    // 2. Signature double-bevel machined aluminum surround + 150° brushed sheen.
    let cx = shell_x + shell_w * 0.5;
    let cy = shell_y + shell_h * 0.5;
    let hw = shell_w * 0.5;
    let hh = shell_h * 0.5;
    let inner_hw = vis_w * 0.5 + ring_w;
    let inner_hh = vis_h * 0.5 + ring_w;
    let inner_r = screen_r + ring_w;
    let outer_trim = mix_color(
        pal.sheen_hi,
        pal.metal_hi,
        if pal.is_dark { 0.42 } else { 0.30 },
    );
    let bevel_skip = {
        let inset = shell_r.max(4.4 * s) + 2.0;
        if shell_w > inset * 2.0 && shell_h > inset * 2.0 {
            SkipInterior::Rect(
                shell_x + inset,
                shell_y + inset,
                shell_x + shell_w - inset,
                shell_y + shell_h - inset,
            )
        } else {
            SkipInterior::None
        }
    };
    canvas.paint_region_skip(
        shell_x,
        shell_y,
        shell_x + shell_w,
        shell_y + shell_h,
        bevel_skip,
        |lx, ly| {
            let d_in = sdf_rounded_rect(
                lx,
                ly,
                vis_w * 0.5,
                vis_h * 0.5,
                inner_hw,
                inner_hh,
                inner_r,
            );
            if d_in < -aa {
                return (0, 0, 0, 0);
            }
            let d_out = sdf_rounded_rect(lx, ly, cx, cy, hw, hh, shell_r);
            if d_out > aa || d_out < -4.4 * s {
                return (0, 0, 0, 0);
            }
            let cov_out = ((aa - d_out) / (2.0 * aa)).clamp(0.0, 1.0);
            let depth = -d_out;
            let (col, alpha) = if depth < 1.0 {
                (pal.edge, 0.85)
            } else if depth < 2.3 * s {
                (outer_trim, if pal.is_dark { 0.56 } else { 0.72 })
            } else if depth < 4.0 * s {
                (pal.sheen_hi, if pal.is_dark { 0.46 } else { 0.60 })
            } else {
                return (0, 0, 0, 0);
            };
            let a = (cov_out * alpha * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );
    canvas.draw_chassis_sheen(
        ArtRect::new(shell_x, shell_y, shell_w, shell_h, shell_r),
        ArtRect::new(
            -ring_w,
            -ring_w,
            vis_w + ring_w * 2.0,
            vis_h + ring_w * 2.0,
            inner_r,
        ),
        pal,
    );

    // 3. Left & right vertically alpha-faded acoustic dot-matrix grilles.
    let gy0 = shell_y + shell_h * 0.25;
    let gy1 = shell_y + shell_h * 0.75;
    let gh = (gy1 - gy0).max(1.0);
    let pitch = (5.0 * s).max(4.0);
    let dot_r = (1.22 * s).max(0.95);
    for gx_base in [shell_x + 11.0 * s, shell_x + shell_w - 11.0 * s - pitch] {
        for col_idx in 0..2 {
            let gx = gx_base + (col_idx as f32) * pitch;
            let mut gy = gy0 + pitch * 0.5;
            while gy < gy1 {
                let u = ((gy - gy0) / gh).clamp(0.0, 1.0);
                let fade = smoothstep(0.0, 0.18, u) * smoothstep(1.0, 0.82, u);
                if fade > 0.04 {
                    canvas.paint_region(
                        gx - dot_r - 1.5,
                        gy - dot_r - 1.5,
                        gx + dot_r + 1.5,
                        gy + dot_r + 2.0,
                        |lx, ly| {
                            let d = (lx - gx).hypot(ly - gy) - dot_r;
                            if d <= aa {
                                let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
                                let a = (cov * fade * 235.0 + 0.5).clamp(0.0, 255.0) as u8;
                                return (pal.edge.r, pal.edge.g, pal.edge.b, a);
                            }
                            let hd = (lx - gx).hypot(ly - (gy + 0.8)) - dot_r;
                            if hd <= aa && ly > gy {
                                let cov = ((aa - hd) / (2.0 * aa)).clamp(0.0, 1.0);
                                let a = (cov * fade * 48.0 + 0.5) as u8;
                                return (pal.hi.r, pal.hi.g, pal.hi.b, a);
                            }
                            (0, 0, 0, 0)
                        },
                    );
                }
                gy += pitch;
            }
        }
    }

    // 4. Bottom-right glowing ice-blue status LED bar.
    let led_w = 13.5 * s;
    let led_h = (2.2 * s).max(1.8);
    let led_x = shell_x + shell_w - 40.0 * s - led_w;
    let led_y = shell_y + shell_h - 7.5 * s - led_h * 0.5;
    let core = mix_color(pal.info, pal.hi, 0.62);
    canvas.draw_led_bar(
        ArtRect::new(led_x, led_y, led_w, led_h, 0.0),
        5.5 * s,
        pal.info,
        core,
    );
}

/// Paint hardware-agnostic precision Development Module fittings (`Compact`):
/// 4 gold corner vias, side gold pin-header contact rows, brushed aluminum MCU
/// shield (zero vendor/chip branding), glowing emerald status LED, 2 tactile
/// micro-switches, and bottom centered USB-C port.
fn paint_compact_art(canvas: &mut ArtCanvas, vis_w: f32, vis_h: f32, pal: DevicePalette) {
    let s = StageFrameKind::compact_scale(vis_w, vis_h);
    let side = (14.0 * s).round();
    let top = (16.0 * s).round();
    let bot = (54.0 * s).round();
    let shell_x = -side;
    let shell_y = -top;
    let shell_w = vis_w + side * 2.0;
    let shell_h = vis_h + top + bot;
    let shell_r = (9.0 * s).round();
    let ring_w = (4.0 * s).round().max(3.0);
    let aa = 0.7 / canvas.dpr;

    // 1. Subtle PCB surface sheen.
    canvas.draw_chassis_sheen(
        ArtRect::new(shell_x, shell_y, shell_w, shell_h, shell_r),
        ArtRect::new(
            -ring_w,
            -ring_w,
            vis_w + ring_w * 2.0,
            vis_h + ring_w * 2.0,
            ring_w + (1.0 * s).round(),
        ),
        pal,
    );

    // 2. 4 gold-ringed corner mounting vias (`8px` diameter, `4px` corner margin).
    let via_inset = 8.0 * s;
    let via_r = 4.0 * s;
    let hole_r = 2.4 * s;
    for &(vx, vy) in &[
        (shell_x + via_inset, shell_y + via_inset),
        (shell_x + shell_w - via_inset, shell_y + via_inset),
        (shell_x + via_inset, shell_y + shell_h - via_inset),
        (shell_x + shell_w - via_inset, shell_y + shell_h - via_inset),
    ] {
        paint_gold_via(canvas, vx, vy, via_r, hole_r, pal);
    }

    // 3. Left & right vertical gold pin-header contact rows (evenly distributed like CSS `round`).
    let contact_y0 = shell_y + 18.0 * s;
    let contact_y1 = shell_y + shell_h - 20.0 * s;
    let span = (contact_y1 - contact_y0).max(0.0);
    let pad_r = 2.2 * s;
    let pad_hole = 1.05 * s;
    let pad_count = ((span / (10.0 * s)).round() as usize).max(1);
    let pitch = if pad_count > 1 {
        span / (pad_count as f32)
    } else {
        0.0
    };
    for cx_col in [shell_x + 5.5 * s, shell_x + shell_w - 5.5 * s] {
        for idx in 0..=pad_count {
            let cy_pad = contact_y0 + (idx as f32) * pitch;
            if cy_pad <= contact_y1 + 0.5 {
                paint_gold_via(canvas, cx_col, cy_pad, pad_r, pad_hole, pal);
            }
        }
    }

    // 4. Lower bay: chunky ~2.13:1 brushed metallic MCU RF shield (strictly hardware-agnostic).
    //    Matches Web `MirvmDeviceFrame` (`64×30` on `156px` shell) and caps width so wide
    //    screens or >3× zoom never stretch the shield into a skinny bar.
    let shield_x = shell_x + 15.0 * s;
    let shield_h = 30.0 * s;
    let shield_w = (shell_w - 92.0 * s).clamp(48.0 * s, 70.0 * s);
    let shield_y = shell_y + shell_h - 13.0 * s - shield_h;
    let shield_r = 3.2 * s;
    let scx = shield_x + shield_w * 0.5;
    let scy = shield_y + shield_h * 0.5;
    let shw = shield_w * 0.5;
    let shh = shield_h * 0.5;
    let shield_hi = mix_color(pal.metal_hi, pal.hi, if pal.is_dark { 0.24 } else { 0.14 });
    let shield_mid = mix_color(pal.metal_hi, pal.metal_lo, 0.58);
    let shield_tail = mix_color(pal.metal_hi, pal.metal_lo, 0.30);
    let bevel_px = (1.3 * s).min(2.2);

    canvas.paint_region(
        shield_x - 2.5,
        shield_y - 2.5,
        shield_x + shield_w + 2.5,
        shield_y + shield_h + 3.5 * s,
        |lx, ly| {
            let d = sdf_rounded_rect(lx, ly, scx, scy, shw, shh, shield_r);
            if d > aa {
                let sd = sdf_rounded_rect(lx, ly - 1.5 * s, scx, scy, shw, shh, shield_r);
                if sd < 2.8 * s {
                    let sh = (1.0 - (sd / (2.8 * s)).clamp(0.0, 1.0)).powi(2)
                        * if pal.is_dark { 0.58 } else { 0.24 };
                    let a = (sh * 255.0 + 0.5) as u8;
                    return (pal.shadow.r, pal.shadow.g, pal.shadow.b, a);
                }
                return (0, 0, 0, 0);
            }
            let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
            let gt = (((lx - shield_x) * 0.64 + (ly - shield_y) * 0.77)
                / (shield_w * 0.64 + shield_h * 0.77).max(1.0))
            .clamp(0.0, 1.0);
            let mut col = if gt < 0.60 {
                mix_color(shield_hi, shield_mid, gt / 0.60)
            } else {
                mix_color(shield_mid, shield_tail, (gt - 0.60) / 0.40)
            };
            if ly < shield_y + bevel_px {
                col = mix_color(col, pal.hi, 0.42);
            } else if ly > shield_y + shield_h - bevel_px {
                col = mix_color(col, pal.edge, 0.52);
            } else if d > -1.0 {
                col = mix_color(col, pal.edge, 0.28);
            }
            let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );

    // Centered laser-etched `"MCU"` mark (clean shield face, matching Web Playground).
    let etch = mix_color(pal.edge, pal.trim, 0.38);
    let glyph_hw = 2.2 * s;
    let glyph_hh = 3.1 * s;
    let glyph_step = 6.5 * s;
    let glyph_r = (0.56 * s).max(0.46);
    for (idx, ch) in ['M', 'C', 'U'].into_iter().enumerate() {
        let gx = scx + (idx as f32 - 1.0) * glyph_step;
        canvas.draw_mini_glyph(
            ch,
            (gx, scy + 0.3 * s),
            (glyph_hw, glyph_hh),
            glyph_r,
            etch,
            0.84,
        );
    }

    // 5. Glowing emerald SMD status LED (`5×3`, right: 66, bottom: 34).
    let led_w = 5.0 * s;
    let led_h = 3.0 * s;
    let led_x = shell_x + shell_w - 71.0 * s;
    let led_y = shell_y + shell_h - 37.0 * s;
    let led_core = mix_color(pal.ok, pal.hi, 0.72);
    canvas.draw_led_bar(
        ArtRect::new(led_x, led_y, led_w, led_h, 0.0),
        4.0 * s,
        pal.ok,
        led_core,
    );

    // 6. Two tactile micro-switches (`17×17`, bottom: 19, right: 42 & 17).
    let sw_size = 17.0 * s;
    let sw_cy = shell_y + shell_h - 27.5 * s;
    for sw_cx in [shell_x + shell_w - 50.5 * s, shell_x + shell_w - 25.5 * s] {
        paint_tactile_switch(canvas, sw_cx, sw_cy, sw_size * 0.5, s, pal);
    }

    // 7. Bottom centered protruding metallic USB-C port (`33×12`, bottom: -5).
    let usb_w = 33.0 * s;
    let usb_h = 12.0 * s;
    let usb_cx = shell_x + shell_w * 0.5;
    let usb_y0 = shell_y + shell_h - 7.0 * s;
    let usb_cy = usb_y0 + usb_h * 0.5;
    let uhw = usb_w * 0.5;
    let uhh = usb_h * 0.5;
    let usb_r = 4.0 * s;

    canvas.paint_region(
        usb_cx - uhw - 2.5,
        usb_y0 - 2.5,
        usb_cx + uhw + 2.5,
        usb_y0 + usb_h + 3.0 * s,
        |lx, ly| {
            let d = sdf_rounded_rect(lx, ly, usb_cx, usb_cy, uhw, uhh, usb_r);
            if d > aa {
                let sd = sdf_rounded_rect(lx, ly - 1.2 * s, usb_cx, usb_cy, uhw, uhh, usb_r);
                if sd < 2.4 * s {
                    let sh = (1.0 - (sd / (2.4 * s)).clamp(0.0, 1.0)).powi(2)
                        * if pal.is_dark { 0.52 } else { 0.22 };
                    let a = (sh * 255.0 + 0.5) as u8;
                    return (pal.shadow.r, pal.shadow.g, pal.shadow.b, a);
                }
                return (0, 0, 0, 0);
            }
            let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
            let u = ((lx - (usb_cx - uhw)) / usb_w).clamp(0.0, 1.0);
            let cyl = 1.0 - ((u - 0.45).abs() / 0.55).clamp(0.0, 1.0);
            let v = ((ly - usb_y0) / usb_h).clamp(0.0, 1.0);
            let mut col = mix_color(
                pal.metal_lo,
                shield_hi,
                (0.35 + cyl * 0.65) * (1.0 - v * 0.35),
            );

            // Inner dark USB-C receptacle cavity (`inset: 6px 4px 1px`).
            let cav_d = sdf_rounded_rect(
                lx,
                ly,
                usb_cx,
                usb_y0 + 8.5 * s,
                uhw - 4.0 * s,
                2.5 * s,
                2.5 * s,
            );
            if cav_d < 0.0 {
                col = mix_color(pal.glass, pal.edge, 0.35);
            } else if ly < usb_y0 + bevel_px {
                col = mix_color(col, pal.hi, 0.48);
            } else if d > -1.0 {
                col = mix_color(col, pal.edge, 0.38);
            }
            let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );
}

fn paint_gold_via(
    canvas: &mut ArtCanvas,
    cx: f32,
    cy: f32,
    r_out: f32,
    r_hole: f32,
    pal: DevicePalette,
) {
    let aa = 0.7 / canvas.dpr;
    canvas.paint_region(
        cx - r_out - 2.0,
        cy - r_out - 2.0,
        cx + r_out + 2.0,
        cy + r_out + 2.0,
        |lx, ly| {
            let dx = lx - cx;
            let dy = ly - cy;
            let r = dx.hypot(dy);
            if r > r_out + 0.9 + aa {
                return (0, 0, 0, 0);
            }
            if r > r_out {
                let cov = ((r_out + 0.9 - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
                let a = (cov * 145.0 + 0.5) as u8;
                return (pal.edge.r, pal.edge.g, pal.edge.b, a);
            }
            let cov = ((r_out - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let hole_t = ((r_hole - r + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let dir = ((-dx - dy) / (r_out * 1.42)).clamp(-1.0, 1.0);
            let ring_col = if dir > 0.0 {
                mix_color(pal.contact, pal.hi, dir * 0.30)
            } else {
                mix_color(pal.contact, pal.edge, (-dir) * 0.25)
            };
            let col = mix_color(ring_col, pal.glass, hole_t);
            let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );
}

fn paint_tactile_switch(
    canvas: &mut ArtCanvas,
    cx: f32,
    cy: f32,
    half: f32,
    s: f32,
    pal: DevicePalette,
) {
    let aa = 0.7 / canvas.dpr;
    let body_r = 3.0 * s;
    let cap_r = 4.3 * s;
    let groove_r = 5.1 * s;
    let rim_r = 5.9 * s;
    let body_hi = mix_color(pal.sheen_hi, pal.sheen_mid, 0.42);
    let body_lo = mix_color(pal.sheen_mid, pal.sheen_lo, 0.55);
    let rim_col = mix_color(pal.sheen_hi, pal.metal_lo, 0.45);
    let bevel_px = (1.2 * s).min(2.0);

    canvas.paint_region(
        cx - half - 2.5,
        cy - half - 2.5,
        cx + half + 2.5,
        cy + half + 3.0 * s,
        |lx, ly| {
            let dx = lx - cx;
            let dy = ly - cy;
            let d = sdf_rounded_rect(dx, dy, 0.0, 0.0, half, half, body_r);
            if d > aa {
                let sd = sdf_rounded_rect(dx, dy - 1.4 * s, 0.0, 0.0, half, half, body_r);
                if sd < 2.4 * s {
                    let sh = (1.0 - (sd / (2.4 * s)).clamp(0.0, 1.0)).powi(2)
                        * if pal.is_dark { 0.55 } else { 0.22 };
                    let a = (sh * 255.0 + 0.5) as u8;
                    return (pal.shadow.r, pal.shadow.g, pal.shadow.b, a);
                }
                return (0, 0, 0, 0);
            }
            let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
            let r = dx.hypot(dy);
            let mut col = if r < cap_r {
                let gt = (((dx + dy) / (cap_r * 2.0)) * 0.6 + 0.5).clamp(0.0, 1.0);
                mix_color(pal.trim, pal.glass, 0.35 + gt * 0.45)
            } else if r < groove_r {
                mix_color(pal.glass, pal.edge, 0.45)
            } else if r < rim_r {
                let t = ((r - groove_r) / (rim_r - groove_r)).clamp(0.0, 1.0);
                mix_color(rim_col, body_hi, t * 0.55)
            } else {
                let gt = (((dx + dy) / (half * 2.0)) * 0.5 + 0.5).clamp(0.0, 1.0);
                mix_color(body_hi, body_lo, gt)
            };
            if d > -1.0 {
                col = mix_color(col, pal.edge, 0.60);
            } else if dy < -half + bevel_px {
                col = mix_color(col, pal.hi, 0.32);
            }
            let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
            (col.r, col.g, col.b, a)
        },
    );
}

#[allow(clippy::too_many_arguments)]
fn paint_top_hardware_button(
    canvas: &mut ArtCanvas,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    shell_top: f32,
    pal: DevicePalette,
) {
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hw = w * 0.5;
    let hh = h * 0.5;
    let aa = 0.7 / canvas.dpr;

    canvas.paint_region(x - 1.5, y - 1.5, x + w + 1.5, shell_top + 1.0, |lx, ly| {
        if ly > shell_top + 0.5 {
            return (0, 0, 0, 0);
        }
        let d = sdf_rounded_rect(lx, ly, cx, cy, hw, hh, radius);
        if d > aa {
            return (0, 0, 0, 0);
        }
        let cov = ((aa - d) / (2.0 * aa)).clamp(0.0, 1.0);
        let v = ((ly - y) / h.max(1.0)).clamp(0.0, 1.0);
        let mut col = mix_color(pal.sheen_hi, pal.trim, v * 0.85);
        if d > -0.95 {
            col = mix_color(col, pal.edge, 0.72);
        } else if ly < y + 1.2 {
            col = mix_color(col, pal.hi, 0.36);
        }
        let a = (cov * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
        (col.r, col.g, col.b, a)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PreviewTheme;
    use crate::preview::hud::studio_theme_for;

    #[test]
    fn device_art_stays_within_bezel_pad_and_keeps_screen_opening_transparent() {
        let cases = [
            (StageFrameKind::Watch, 240u16, 240u16),
            (StageFrameKind::Watch, 300, 300),
            (StageFrameKind::Watch, 810, 810),
            (StageFrameKind::Handheld, 320, 240),
            (StageFrameKind::Bar, 480, 160),
            (StageFrameKind::Compact, 128, 128),
            (StageFrameKind::Compact, 256, 256),
            (StageFrameKind::Compact, 384, 384),
            (StageFrameKind::Compact, 512, 512),
        ];

        for theme_mode in [PreviewTheme::Dark, PreviewTheme::Light] {
            let pal = DevicePalette::from_theme(&studio_theme_for(theme_mode));
            for (kind, w, h) in cases {
                let geom = kind.chassis_geometry(f32::from(w), f32::from(h));
                let entry =
                    build_device_art(kind, w, h, 1, pal).expect("device artwork builds cleanly");
                assert!(
                    entry.pad_l <= geom.pad_l.to_f32()
                        && entry.pad_t <= geom.pad_t.to_f32()
                        && entry.pad_r <= geom.pad_r.to_f32()
                        && entry.pad_b <= geom.pad_b.to_f32(),
                    "{kind:?} ({w}×{h}) padding ({}, {}, {}, {}) exceeded dynamic chassis pad ({}, {}, {}, {})",
                    entry.pad_l,
                    entry.pad_t,
                    entry.pad_r,
                    entry.pad_b,
                    geom.pad_l.to_f32(),
                    geom.pad_t.to_f32(),
                    geom.pad_r.to_f32(),
                    geom.pad_b.to_f32(),
                );

                let pixels = entry
                    .texture
                    .read_pixels()
                    .expect("device art pixels readable");
                // Center of the screen opening must always be 100% transparent.
                let cx = (entry.pad_l + f32::from(w) * 0.5) as i32;
                let cy = (entry.pad_t + f32::from(h) * 0.5) as i32;
                let center = pixels.get_pixel(cx, cy);
                assert_eq!(
                    center.a, 0,
                    "{kind:?} ({w}×{h}) screen center ({cx},{cy}) must be transparent"
                );

                // For Watch at any scale (including 4× 810×810), verify upper and
                // lower straps tuck seamlessly behind the curved bezel outer edges
                // with zero horizontal gap.
                if kind == StageFrameKind::Watch {
                    let d = f32::from(w.min(h));
                    let s = (d / 240.0).clamp(0.55, 1.25);
                    let outer_r = d * 0.5 + (21.0 * s).round();
                    let shoulder_dx = outer_r * 0.48;
                    let shoulder_dy = (outer_r * outer_r - shoulder_dx * shoulder_dx).sqrt() + 2.0;
                    for sign in [-1.0f32, 1.0f32] {
                        let sx = (entry.pad_l + f32::from(w) * 0.5 + shoulder_dx).round() as i32;
                        let sy =
                            (entry.pad_t + f32::from(h) * 0.5 + sign * shoulder_dy).round() as i32;
                        let px = pixels.get_pixel(sx, sy);
                        assert!(
                            px.a > 120,
                            "Watch ({w}×{h}) strap shoulder at ({sx},{sy}) must tuck cleanly behind bezel (alpha={})",
                            px.a
                        );
                    }
                }
            }
        }
    }
}
