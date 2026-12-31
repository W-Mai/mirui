//! Studio stage canvas split into three dirty-isolated views matching Web
//! Playground's `.mv-stage-pane` + `MirvmDeviceFrame` aesthetic:
//!
//! - [`StageDotGridView`]: cached `160×160` opaque RGBA `10×10px` drafting
//!   dot-grid tile blitted via `memcpy` fast path, bound only to `grid_alpha`
//!   so morph transitions never dirty the surrounding stage margin and
//!   steady-state Guest ticks short-circuit in O(1) when `paint.clip()` lies
//!   wholly inside `guest_rect`.
//! - [`StageBezelView`]: tightly bounded `Position::Absolute` unified morphing
//!   device chassis (`540ms cubic-bezier(.42, 0, .18, 1)`) paired with cached
//!   HiDPI hardware fittings from [`super::device_art`] that cross-fade cleanly
//!   across `Free`, `Compact`, `Watch`, `Handheld`, `Bar`, and `Custom` with
//!   zero interior overdraw behind the opaque Guest viewport.
//! - [`GuestViewportView`]: pure read-only Guest framebuffer blit (hitting
//!   `blit_1to1_fast`/`blit_2to2_fast` `memcpy` for flat rows and antialiased
//!   rounded/circular clipping for `Handheld`, `Bar`, and `Watch`), plus
//!   clipped pixel grid and eyedropper highlight.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::theme::Theme;
use mirui::ui::view::PaintCtx;

use super::device_art::{ArtCachePolicy, DevicePalette, with_device_art};
use super::state::SharedHostState;
use super::style::{
    BORDER, CANVAS, CASE_EDGE, CASE_GLASS, CASE_HIGHLIGHT, CASE_HOUSING, CASE_LIP, CASE_PCB, INFO,
    INK, MUTED, OK, PRIMARY, RULE, SHADOW, STAGE_DOT, WELL,
};

/// Hardware-agnostic abstract viewport form factor selectable from the
/// Device & Display picker (no vendor/chip branding).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageFrameKind {
    #[default]
    Free,
    /// Compact development module display (`128×128`).
    Compact,
    /// Circular dial display (`240×240`) with round screen clip & side crown.
    Watch,
    /// Rounded-square curved-corner display (`240×240`, `R=28`).
    Squircle,
    /// Vertical pill / runway wearable display (`200×360`, `R=100`).
    VRunway,
    /// Horizontal pill / runway bar display (`360×180`, `R=90`).
    HRunway,
    /// Landscape handheld enclosure (`320×240`) with ergonomic control silhouettes.
    Handheld,
    /// Wide bar instrument strip (`480×160`) with side acoustic grilles.
    Bar,
    /// Connected live hardware geometry synced via `--device`.
    LiveDevice,
    /// Arbitrary locked dimensions (from `#[preview(size = ...)]`, `--size`, or rotate).
    Custom,
}

/// Complete morphable chassis geometry derived for a [`StageFrameKind`] at
/// visual screen size `(vis_w, vis_h)`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChassisGeometry {
    pub inset_l: Fixed,
    pub inset_t: Fixed,
    pub inset_r: Fixed,
    pub inset_b: Fixed,
    pub clearance_l: Fixed,
    pub clearance_t: Fixed,
    pub clearance_r: Fixed,
    pub clearance_b: Fixed,
    /// Tight per-form-factor coverage padding around `dst` so `Free` mode
    /// stays flush above the floating Stage Dock (zero spurious `BackgroundBlur`
    /// invalidation) while hardware modes enclose straps, triggers, and shadows.
    pub pad_l: Fixed,
    pub pad_t: Fixed,
    pub pad_r: Fixed,
    pub pad_b: Fixed,
    pub shell_radius: Fixed,
    pub screen_radius: Fixed,
    pub ring_w: Fixed,
    pub shell_alpha: Fixed,
    pub free_alpha: Fixed,
    pub custom_ticks_alpha: Fixed,
    pub pcb_t: Fixed,
    pub lip_alpha: Fixed,
}

impl StageFrameKind {
    /// Short human-readable label for compact dock triggers and preset cards.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Compact => "Dev Board",
            Self::Watch => "Watch",
            Self::Squircle => "Squircle",
            Self::VRunway => "V-Runway",
            Self::HRunway => "H-Runway",
            Self::Handheld => "Handheld",
            Self::Bar => "Wide Bar",
            Self::LiveDevice => "Device",
            Self::Custom => "Custom",
        }
    }

    /// Logical preset `(width, height)` for the locked form factors.
    pub const fn preset_size(self) -> Option<(u16, u16)> {
        match self {
            Self::Compact => Some((128, 128)),
            Self::Watch => Some((240, 240)),
            Self::Squircle => Some((240, 240)),
            Self::VRunway => Some((200, 360)),
            Self::HRunway => Some((360, 180)),
            Self::Handheld => Some((320, 240)),
            Self::Bar => Some((480, 160)),
            Self::Free | Self::LiveDevice | Self::Custom => None,
        }
    }

    /// Logical physical cover-glass corner radius associated with each preset.
    pub const fn physical_radius(self) -> u16 {
        match self {
            Self::Watch => 120,
            Self::Squircle => 28,
            Self::VRunway => 100,
            Self::HRunway => 90,
            Self::Bar => 9,
            Self::Handheld => 5,
            Self::Compact => 1,
            Self::Free | Self::LiveDevice | Self::Custom => 0,
        }
    }

    /// Match a preset `(w, h, radius)` back to its form factor, falling back to `Custom`.
    pub const fn from_preset_size(w: u16, h: u16) -> Self {
        match (w, h) {
            (128, 128) => Self::Compact,
            (240, 240) => Self::Watch,
            (200, 360) => Self::VRunway,
            (360, 180) => Self::HRunway,
            (320, 240) => Self::Handheld,
            (480, 160) => Self::Bar,
            _ => Self::Custom,
        }
    }

    /// Match `(w, h, screen_radius)` back to the best matching form factor.
    pub const fn from_physical(w: u16, h: u16, screen_radius: u16) -> Self {
        match (w, h) {
            (128, 128) if screen_radius <= 2 => Self::Compact,
            (240, 240) if screen_radius >= 100 => Self::Watch,
            (240, 240) if screen_radius >= 12 => Self::Squircle,
            (200, 360) if screen_radius >= 60 => Self::VRunway,
            (360, 180) if screen_radius >= 60 => Self::HRunway,
            (320, 240) if screen_radius <= 10 => Self::Handheld,
            (480, 160) if screen_radius <= 16 => Self::Bar,
            _ => Self::Custom,
        }
    }

    /// Uniform visual scale factor for the `128×128` Development Module chassis
    /// so PCB border, MCU shield (`~2.13:1`), switches, LED, and USB-C scale
    /// proportionally across `1×`–`3×` without stretching into a wide bar.
    #[inline]
    pub(crate) fn compact_scale(vis_w: f32, vis_h: f32) -> f32 {
        (vis_w.min(vis_h) / 128.0).clamp(0.85, 3.0)
    }

    /// Unified morphable chassis geometry and outer hardware clearances at
    /// visual screen dimensions `(vis_w, vis_h)`.
    pub(crate) fn chassis_geometry(self, vis_w: f32, vis_h: f32) -> ChassisGeometry {
        let f = Fixed::from_f32;
        match self {
            Self::Free => ChassisGeometry {
                inset_l: Fixed::ZERO,
                inset_t: Fixed::ZERO,
                inset_r: Fixed::ZERO,
                inset_b: Fixed::ZERO,
                clearance_l: Fixed::ONE,
                clearance_t: Fixed::ONE,
                clearance_r: Fixed::ONE,
                clearance_b: Fixed::ONE,
                pad_l: Fixed::from_int(10),
                pad_t: Fixed::from_int(10),
                pad_r: Fixed::from_int(10),
                pad_b: Fixed::from_int(14),
                shell_radius: Fixed::from_int(2),
                screen_radius: Fixed::ZERO,
                ring_w: Fixed::ZERO,
                shell_alpha: Fixed::ZERO,
                free_alpha: Fixed::ONE,
                custom_ticks_alpha: Fixed::ZERO,
                pcb_t: Fixed::ZERO,
                lip_alpha: Fixed::ZERO,
            },
            Self::Custom => ChassisGeometry {
                inset_l: Fixed::from_int(2),
                inset_t: Fixed::from_int(2),
                inset_r: Fixed::from_int(2),
                inset_b: Fixed::from_int(2),
                clearance_l: Fixed::from_int(12),
                clearance_t: Fixed::from_int(12),
                clearance_r: Fixed::from_int(12),
                clearance_b: Fixed::from_int(12),
                pad_l: Fixed::from_int(14),
                pad_t: Fixed::from_int(14),
                pad_r: Fixed::from_int(14),
                pad_b: Fixed::from_int(16),
                shell_radius: Fixed::from_int(4),
                screen_radius: Fixed::ZERO,
                ring_w: Fixed::ZERO,
                shell_alpha: Fixed::ZERO,
                free_alpha: Fixed::ONE,
                custom_ticks_alpha: Fixed::ONE,
                pcb_t: Fixed::ZERO,
                lip_alpha: Fixed::ZERO,
            },
            Self::Compact => {
                let s = Self::compact_scale(vis_w, vis_h);
                let side = (14.0 * s).round();
                let top = (16.0 * s).round();
                let bot = (54.0 * s).round();
                ChassisGeometry {
                    inset_l: f(side),
                    inset_t: f(top),
                    inset_r: f(side),
                    inset_b: f(bot),
                    clearance_l: Fixed::ZERO,
                    clearance_t: Fixed::ZERO,
                    clearance_r: Fixed::ZERO,
                    clearance_b: f((7.0 * s).ceil()),
                    pad_l: f(side + 14.0),
                    pad_t: f(top + 14.0),
                    pad_r: f(side + 14.0),
                    pad_b: f(bot + (10.0 * s).ceil().max(24.0)),
                    shell_radius: f((9.0 * s).round()),
                    screen_radius: f((1.0 * s).round()),
                    ring_w: f((4.0 * s).round().max(3.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ONE,
                    lip_alpha: Fixed::ONE,
                }
            }
            Self::Watch => {
                let d = vis_w.min(vis_h);
                let s = (d / 240.0).clamp(0.55, 1.25);
                let rim = (21.0 * s).round();
                let band_over = (62.0 * s).ceil();
                let crown_over = (10.0 * s).ceil();
                ChassisGeometry {
                    inset_l: f(rim),
                    inset_t: f(rim),
                    inset_r: f(rim),
                    inset_b: f(rim),
                    clearance_l: Fixed::ZERO,
                    clearance_t: f(band_over),
                    clearance_r: f(crown_over),
                    clearance_b: f(band_over),
                    pad_l: f(rim + 14.0),
                    pad_t: f(rim + (64.0 * s).ceil().max(24.0)),
                    pad_r: f(rim + (16.0 * s).ceil().max(16.0)),
                    pad_b: f(rim + (64.0 * s).ceil().max(24.0)),
                    shell_radius: f((d * 0.5 + rim).round()),
                    screen_radius: f((d * 0.5).floor()),
                    ring_w: f((5.0 * s).round().max(3.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ZERO,
                    lip_alpha: Fixed::ZERO,
                }
            }
            Self::Squircle | Self::LiveDevice => {
                let d = vis_w.min(vis_h);
                let s = (d / 240.0).clamp(0.55, 1.35);
                let rim = (14.0 * s).round();
                let screen_r = (28.0 * s).round().min(d * 0.5);
                ChassisGeometry {
                    inset_l: f(rim),
                    inset_t: f(rim),
                    inset_r: f(rim),
                    inset_b: f(rim),
                    clearance_l: Fixed::from_int(6),
                    clearance_t: Fixed::from_int(6),
                    clearance_r: Fixed::from_int(6),
                    clearance_b: Fixed::from_int(6),
                    pad_l: f(rim + 14.0),
                    pad_t: f(rim + 14.0),
                    pad_r: f(rim + 14.0),
                    pad_b: f(rim + 22.0),
                    shell_radius: f((screen_r + rim).round()),
                    screen_radius: f(screen_r),
                    ring_w: f((4.0 * s).round().max(3.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ZERO,
                    lip_alpha: Fixed::ONE,
                }
            }
            Self::VRunway => {
                let s = (vis_w / 200.0).clamp(0.55, 1.25);
                let side = (14.0 * s).round();
                let vert = (16.0 * s).round();
                let screen_r = (vis_w * 0.5).floor();
                ChassisGeometry {
                    inset_l: f(side),
                    inset_t: f(vert),
                    inset_r: f(side),
                    inset_b: f(vert),
                    clearance_l: Fixed::from_int(6),
                    clearance_t: Fixed::from_int(10),
                    clearance_r: Fixed::from_int(6),
                    clearance_b: Fixed::from_int(10),
                    pad_l: f(side + 14.0),
                    pad_t: f(vert + 18.0),
                    pad_r: f(side + 14.0),
                    pad_b: f(vert + 24.0),
                    shell_radius: f((screen_r + side).round()),
                    screen_radius: f(screen_r),
                    ring_w: f((4.0 * s).round().max(3.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ZERO,
                    lip_alpha: Fixed::ONE,
                }
            }
            Self::HRunway => {
                let s = (vis_h / 180.0).clamp(0.55, 1.25);
                let side = (16.0 * s).round();
                let vert = (14.0 * s).round();
                let screen_r = (vis_h * 0.5).floor();
                ChassisGeometry {
                    inset_l: f(side),
                    inset_t: f(vert),
                    inset_r: f(side),
                    inset_b: f(vert),
                    clearance_l: Fixed::from_int(8),
                    clearance_t: Fixed::from_int(6),
                    clearance_r: Fixed::from_int(8),
                    clearance_b: Fixed::from_int(6),
                    pad_l: f(side + 16.0),
                    pad_t: f(vert + 14.0),
                    pad_r: f(side + 16.0),
                    pad_b: f(vert + 22.0),
                    shell_radius: f((screen_r + vert).round()),
                    screen_radius: f(screen_r),
                    ring_w: f((4.0 * s).round().max(3.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ZERO,
                    lip_alpha: Fixed::ONE,
                }
            }
            Self::Handheld => {
                let s = (vis_h / 240.0).clamp(0.55, 1.15);
                let side = (78.0 * s).round();
                let vert = (19.0 * s).round();
                ChassisGeometry {
                    inset_l: f(side),
                    inset_t: f(vert),
                    inset_r: f(side),
                    inset_b: f(vert),
                    clearance_l: Fixed::ZERO,
                    clearance_t: f((6.0 * s).ceil()),
                    clearance_r: Fixed::ZERO,
                    clearance_b: Fixed::ZERO,
                    pad_l: f(side + 14.0),
                    pad_t: f(vert + (10.0 * s).ceil().max(14.0)),
                    pad_r: f(side + 14.0),
                    pad_b: f(vert + 24.0),
                    shell_radius: f((39.0 * s).round()),
                    screen_radius: f((5.0 * s).round()),
                    ring_w: f((7.0 * s).round().max(4.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ZERO,
                    lip_alpha: Fixed::ONE,
                }
            }
            Self::Bar => {
                let s = (vis_h / 160.0).clamp(0.60, 1.15);
                let side = (32.0 * s).round();
                let vert = (15.0 * s).round();
                ChassisGeometry {
                    inset_l: f(side),
                    inset_t: f(vert),
                    inset_r: f(side),
                    inset_b: f(vert),
                    clearance_l: Fixed::ZERO,
                    clearance_t: f((5.0 * s).ceil()),
                    clearance_r: Fixed::ZERO,
                    clearance_b: Fixed::ZERO,
                    pad_l: f(side + 14.0),
                    pad_t: f(vert + (9.0 * s).ceil().max(14.0)),
                    pad_r: f(side + 14.0),
                    pad_b: f(vert + 24.0),
                    shell_radius: f((25.0 * s).round()),
                    screen_radius: f((9.0 * s).round()),
                    ring_w: f((5.0 * s).round().max(3.0)),
                    shell_alpha: Fixed::ONE,
                    free_alpha: Fixed::ZERO,
                    custom_ticks_alpha: Fixed::ZERO,
                    pcb_t: Fixed::ZERO,
                    lip_alpha: Fixed::ONE,
                }
            }
        }
    }

    /// Total outer surround `(left, top, right, bottom)` including hardware
    /// overhang clearance, used when fitting and centering the stage viewport.
    pub(crate) fn total_insets(self, vis_w: f32, vis_h: f32) -> (f32, f32, f32, f32) {
        let g = self.chassis_geometry(vis_w, vis_h);
        (
            (g.inset_l + g.clearance_l).to_f32(),
            (g.inset_t + g.clearance_t).to_f32(),
            (g.inset_r + g.clearance_r).to_f32(),
            (g.inset_b + g.clearance_b).to_f32(),
        )
    }
}

/// Web-aligned `10×10px` fine drafting dot-grid tile (`160×160` opaque RGBA).
const DOT_STEP_PX: i32 = 10;
const DOT_TILE_CELLS: i32 = 16;
const DOT_TILE_PX: i32 = DOT_STEP_PX * DOT_TILE_CELLS;

struct DotGridTile {
    surface: Color,
    dot: Color,
    texture: Texture<'static>,
}

impl DotGridTile {
    fn new(surface: Color, dot: Color) -> Option<Self> {
        let side = DOT_TILE_PX as usize;
        let mut bytes = AlignedBytes::zeroed(side * side * 4, 16)?;
        let bg_px = [surface.r, surface.g, surface.b, 255];
        let dot_px = [dot.r, dot.g, dot.b, 255];
        let slice = bytes.as_mut_slice();
        for px in slice.chunks_exact_mut(4) {
            px.copy_from_slice(&bg_px);
        }
        let step = DOT_STEP_PX as usize;
        let half = step / 2;
        for cy in 0..DOT_TILE_CELLS as usize {
            let y = half + cy * step;
            let row_off = y * side * 4;
            for cx in 0..DOT_TILE_CELLS as usize {
                let x = half + cx * step;
                let off = row_off + x * 4;
                slice[off..off + 4].copy_from_slice(&dot_px);
            }
        }
        let shared = SharedTexturePixels::new(bytes);
        let texture = Texture::from_shared_pixels(
            shared,
            DOT_TILE_PX as u16,
            DOT_TILE_PX as u16,
            ColorFormat::RGBA8888,
        )
        .ok()?;
        Some(Self {
            surface,
            dot,
            texture,
        })
    }
}

thread_local! {
    static DOT_GRID_TILE: RefCell<Option<DotGridTile>> = const { RefCell::new(None) };
}

/// Draw a clipped 1px source-pixel boundary grid aligned to `src_w × src_h`
/// inside `dst`, emitting only grid lines that intersect `paint.clip()`.
pub(crate) fn draw_pixel_grid(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    src_w: u16,
    src_h: u16,
    color: Color,
    opa: u8,
) {
    if opa == 0 || (src_w <= 1 && src_h <= 1) {
        return;
    }
    let Some(vis) = dst.intersect(&paint.clip()) else {
        return;
    };
    let sw = src_w.max(1);
    let sh = src_h.max(1);
    let px_w = dst.w.to_f32() / f32::from(sw);
    let px_h = dst.h.to_f32() / f32::from(sh);
    if px_w < 3.0 || px_h < 3.0 {
        return;
    }
    let start_col = (((vis.x - dst.x).to_f32() / px_w).floor().max(1.0) as u16).min(sw);
    let end_col = (((vis.x + vis.w - dst.x).to_f32() / px_w).ceil().max(0.0) as u16).min(sw);
    let start_row = (((vis.y - dst.y).to_f32() / px_h).floor().max(1.0) as u16).min(sh);
    let end_row = (((vis.y + vis.h - dst.y).to_f32() / px_h).ceil().max(0.0) as u16).min(sh);
    let transform = paint.transform();
    let quad = paint.quad();
    for gx in start_col..end_col {
        let x = dst.x.to_f32() + (f32::from(gx) * px_w).round();
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(Fixed::from_f32(x), vis.y, Fixed::ONE, vis.h),
            transform,
            quad,
            color,
            radius: Fixed::ZERO,
            opa,
        });
    }
    for gy in start_row..end_row {
        let y = dst.y.to_f32() + (f32::from(gy) * px_h).round();
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(vis.x, Fixed::from_f32(y), vis.w, Fixed::ONE),
            transform,
            quad,
            color,
            radius: Fixed::ZERO,
            opa,
        });
    }
}

/// Snap an animated stage rect to integer logical coordinates so `StageBezelView`
/// and `GuestViewportView` remain pixel-flush with zero subpixel seams and hit
/// the aligned SW border/blit fast paths on every morph frame.
#[inline]
pub(crate) fn snap_stage_rect(rect: Rect) -> Rect {
    Rect::new(
        rect.x.round(),
        rect.y.round(),
        rect.w.round().max(Fixed::ONE),
        rect.h.round().max(Fixed::ONE),
    )
}

/// Exact O(1) test for whether every point of `inner` lies strictly inside the
/// opaque rounded rectangle `(outer, corner_radius)` (inset by `1px` for AA).
/// Lets `StageDotGridView` and `StageBezelView` short-circuit in O(1) even for
/// partial Guest damage near the circular rim of a `4×` Watch dial.
fn rect_inside_rounded_rect(inner: Rect, outer: Rect, corner_radius: Fixed) -> bool {
    let x0 = inner.x.to_f32();
    let y0 = inner.y.to_f32();
    let x1 = (inner.x + inner.w).to_f32();
    let y1 = (inner.y + inner.h).to_f32();
    let ox0 = outer.x.to_f32();
    let oy0 = outer.y.to_f32();
    let ox1 = (outer.x + outer.w).to_f32();
    let oy1 = (outer.y + outer.h).to_f32();
    if x0 < ox0 || y0 < oy0 || x1 > ox1 || y1 > oy1 {
        return false;
    }
    let r = corner_radius
        .to_f32()
        .max(0.0)
        .min((ox1 - ox0).min(oy1 - oy0) * 0.5);
    if r <= 0.5 {
        return true;
    }
    let safe_r = (r - 1.5).max(0.0);
    let safe_r2 = safe_r * safe_r;
    // Check the 4 corners of `inner` against the 4 rounded corner arcs of `outer`.
    let cx_l = ox0 + r;
    let cx_r = ox1 - r;
    let cy_t = oy0 + r;
    let cy_b = oy1 - r;
    for (px, py) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
        let dx = if px < cx_l {
            cx_l - px
        } else if px > cx_r {
            px - cx_r
        } else {
            0.0
        };
        let dy = if py < cy_t {
            cy_t - py
        } else if py > cy_b {
            py - cy_b
        } else {
            0.0
        };
        if dx > 0.0 && dy > 0.0 && dx * dx + dy * dy > safe_r2 {
            return false;
        }
    }
    true
}

/// Largest axis-aligned rectangle guaranteed 100% covered by an opaque rounded
/// rectangle `(dst, corner_radius)` plus an optional extra snap margin.
/// For corner radius `r`, the arc crosses the 45° diagonal at
/// `r * (1 - 1/sqrt(2)) ≈ 0.293 * r`, so insetting by `(r * 0.32).ceil()` stays
/// safely inside with zero corner artifacts.
fn opaque_inner_rect_with_margin(
    dst: Rect,
    corner_radius: Fixed,
    extra_margin: f32,
) -> Option<Rect> {
    let r = corner_radius
        .to_f32()
        .max(0.0)
        .min(dst.w.min(dst.h).to_f32() * 0.5);
    let pad = if r <= 0.5 {
        extra_margin
    } else {
        (r * 0.32).ceil() + 1.0 + extra_margin
    };
    let w = dst.w.to_f32() - pad * 2.0;
    let h = dst.h.to_f32() - pad * 2.0;
    (w > 4.0 && h > 4.0).then(|| {
        Rect::new(
            Fixed::from_f32((dst.x.to_f32() + pad).ceil()),
            Fixed::from_f32((dst.y.to_f32() + pad).ceil()),
            Fixed::from_f32(w.floor()),
            Fixed::from_f32(h.floor()),
        )
    })
}

#[inline]
fn opaque_inner_rect(dst: Rect, corner_radius: Fixed) -> Option<Rect> {
    opaque_inner_rect_with_margin(dst, corner_radius, 0.0)
}

/// Submit a draw command clipped strictly to `bounds ∩ raw ∩ paint.clip()`
/// minus the guaranteed-opaque `inner_occ` Guest screen interior, ensuring
/// zero interior overdraw at every opacity and zero bleed outside `raw`.
#[inline]
fn draw_outside_occ(
    paint: &mut PaintCtx<'_>,
    cmd: &DrawCommand<'_>,
    bounds: Rect,
    raw: Rect,
    inner_occ: Option<Rect>,
) {
    let Some(vis) = bounds
        .intersect(&raw)
        .and_then(|r| r.intersect(&paint.clip()))
    else {
        return;
    };
    let (strips, len) = match inner_occ {
        Some(occ) => subtract_rect(vis, occ),
        None => ([vis, Rect::ZERO, Rect::ZERO, Rect::ZERO], 1),
    };
    for &strip in &strips[..len] {
        paint.draw_clipped(cmd, strip);
    }
}

#[inline]
fn mix(a: Color, b: Color, t: f32) -> Color {
    a.blend_with(b, Fixed::from_f32(t.clamp(0.0, 1.0)))
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageDotGridView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Animated dot-grid opacity (`1.0` on UI stage, `0.0` in full-bleed Asset / HUD-hidden mode).
    #[property]
    pub(crate) bezel_alpha: Fixed,
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageBezelView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Active target abstract form factor (guides incoming vs outgoing fittings choreography).
    #[property]
    pub(crate) frame_kind: StageFrameKind,
    /// Master shell visibility (`0.0` hidden / asset mode ↔ `1.0` active).
    #[property]
    pub(crate) bezel_alpha: Fixed,
    /// Animated tight coverage padding matching `StageBezelView`'s own `left/top/width/height`.
    #[property]
    pub(crate) pad_l: Fixed,
    #[property]
    pub(crate) pad_t: Fixed,
    #[property]
    pub(crate) pad_r: Fixed,
    #[property]
    pub(crate) pad_b: Fixed,
    /// Animated unified chassis surround insets around the Guest screen.
    #[property]
    pub(crate) inset_l: Fixed,
    #[property]
    pub(crate) inset_t: Fixed,
    #[property]
    pub(crate) inset_r: Fixed,
    #[property]
    pub(crate) inset_b: Fixed,
    /// Animated unified chassis outer corner radius.
    #[property]
    pub(crate) shell_radius: Fixed,
    /// Animated Guest screen opening corner radius.
    #[property]
    pub(crate) screen_radius: Fixed,
    /// Animated recessed `#06080b` glass ring width around the screen opening.
    #[property]
    pub(crate) ring_w: Fixed,
    /// Animated device housing opacity (`1.0` on hardware frames, `0.0` on Free/Custom).
    #[property]
    pub(crate) shell_alpha: Fixed,
    /// Animated Studio artboard card border opacity (`1.0` on Free/Custom, `0.0` on hardware frames).
    #[property]
    pub(crate) free_alpha: Fixed,
    /// Animated corner registration ticks opacity (`1.0` on Custom, `0.0` elsewhere).
    #[property]
    pub(crate) custom_ticks_alpha: Fixed,
    /// Animated material blend (`0.0` anodized housing ↔ `1.0` Compact PCB board).
    #[property]
    pub(crate) pcb_t: Fixed,
    /// Animated lower 3D thickness lip opacity (`0.0` on Watch/Free, `1.0` on slab housings).
    #[property]
    pub(crate) lip_alpha: Fixed,
    /// Choreographed per-device hardware fittings visibility (`FITTINGS_FADE`).
    #[property]
    pub(crate) compact_alpha: Fixed,
    #[property]
    pub(crate) watch_alpha: Fixed,
    #[property]
    pub(crate) handheld_alpha: Fixed,
    #[property]
    pub(crate) bar_alpha: Fixed,
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct GuestViewportView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Reactive revision counter bound from `PreviewHud::frame_rev` so Guest
    /// pixel updates mark ONLY this viewport widget dirty.
    #[property]
    pub(crate) rev: u64,
    #[property]
    pub(crate) pixel_grid: bool,
    /// Animated rounded screen clip radius (`0` for Free/Compact, `5`/`9` for Handheld/Bar, `d/2` for Watch).
    #[property]
    pub(crate) screen_radius: Fixed,
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct PreviewTileThumbView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    #[property]
    pub(crate) index: usize,
    #[property]
    pub(crate) rev: u64,
}

/// Subtract an opaque `occluder` rect from `area`, returning up to 4 disjoint
/// exposed strips on the stack (zero heap allocations).
fn subtract_rect(area: Rect, occluder: Rect) -> ([Rect; 4], usize) {
    let Some(hit) = area.intersect(&occluder) else {
        return ([area, Rect::ZERO, Rect::ZERO, Rect::ZERO], 1);
    };
    let mut out = [Rect::ZERO; 4];
    let mut len = 0usize;
    let ax1 = area.x + area.w;
    let ay1 = area.y + area.h;
    let hx1 = hit.x + hit.w;
    let hy1 = hit.y + hit.h;
    if hit.y > area.y {
        out[len] = Rect::new(area.x, area.y, area.w, hit.y - area.y);
        len += 1;
    }
    if ay1 > hy1 {
        out[len] = Rect::new(area.x, hy1, area.w, ay1 - hy1);
        len += 1;
    }
    if hit.x > area.x {
        out[len] = Rect::new(area.x, hit.y, hit.x - area.x, hit.h);
        len += 1;
    }
    if ax1 > hx1 {
        out[len] = Rect::new(hx1, hit.y, ax1 - hx1, hit.h);
        len += 1;
    }
    (out, len)
}

#[mirui::view(component = StageDotGridView, name = "StageDotGridView", priority = 50)]
pub(crate) fn stage_dot_grid_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let clip = paint.clip();
    let Some(vis) = rect.intersect(&clip) else {
        return;
    };

    // Subtract the guaranteed-opaque interior of `GuestViewportView` using its
    // exact current-frame stage-local `Style` rect & `screen_radius` sampled
    // after `PropertyAnimationPool::advance` in `PreRender`. This skips ~90-98%
    // of dot-grid tiling across steady-state ticks, OS window drag-resizes, and
    // 540ms morphs while keeping rounded/circular Watch corners ghost-free.
    let occluder = {
        let st = shared.borrow();
        if st.preview_matrix_open || st.frame.is_none() {
            None
        } else if st.session.is_asset_mode() {
            Some(rect)
        } else if let Some(local) = st.live_guest_local_rect {
            let live_rect = snap_stage_rect(Rect::new(
                rect.x + local.x,
                rect.y + local.y,
                local.w,
                local.h,
            ));
            if rect_inside_rounded_rect(vis, live_rect, st.live_screen_radius) {
                return;
            }
            opaque_inner_rect_with_margin(live_rect, st.live_screen_radius, 1.0)
        } else {
            None
        }
    };

    let (strips, strip_len) = match occluder {
        Some(occ) => subtract_rect(vis, occ),
        None => ([vis, Rect::ZERO, Rect::ZERO, Rect::ZERO], 1),
    };
    if strip_len == 0 {
        return;
    }

    let grid_alpha = comp.bezel_alpha.to_f32().clamp(0.0, 1.0);
    let surface = theme.resolve(CANVAS);
    let transform = paint.transform();
    let quad = paint.quad();

    if grid_alpha <= 0.02 {
        for &strip in &strips[..strip_len] {
            paint.draw(&DrawCommand::Fill {
                area: strip,
                transform,
                quad,
                color: surface,
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
        return;
    }

    let dot_color = theme.resolve(STAGE_DOT);
    let dot_opa = (grid_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    if dot_opa < 255 {
        for &strip in &strips[..strip_len] {
            paint.draw(&DrawCommand::Fill {
                area: strip,
                transform,
                quad,
                color: surface,
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
    }
    if dot_opa == 0 {
        return;
    }

    let ox = rect.x.to_int();
    let oy = rect.y.to_int();
    DOT_GRID_TILE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let needs_build = !matches!(
            guard.as_ref(),
            Some(t) if t.surface == surface && t.dot == dot_color
        );
        if needs_build {
            *guard = DotGridTile::new(surface, dot_color);
        }
        let tile_size = Point {
            x: Fixed::from_int(DOT_TILE_PX),
            y: Fixed::from_int(DOT_TILE_PX),
        };
        for &strip in &strips[..strip_len] {
            let vx0 = strip.x.floor().to_int();
            let vy0 = strip.y.floor().to_int();
            let vx1 = (strip.x + strip.w).ceil().to_int();
            let vy1 = (strip.y + strip.h).ceil().to_int();
            if vx1 <= vx0 || vy1 <= vy0 {
                continue;
            }
            if let Some(tile) = guard.as_ref() {
                let tx0 = (vx0 - ox).div_euclid(DOT_TILE_PX);
                let ty0 = (vy0 - oy).div_euclid(DOT_TILE_PX);
                let tx1 = (vx1 - ox - 1).div_euclid(DOT_TILE_PX);
                let ty1 = (vy1 - oy - 1).div_euclid(DOT_TILE_PX);
                for ty in ty0..=ty1 {
                    let py = Fixed::from_int(oy + ty * DOT_TILE_PX);
                    for tx in tx0..=tx1 {
                        let px = Fixed::from_int(ox + tx * DOT_TILE_PX);
                        paint.draw(&DrawCommand::Blit {
                            pos: Point { x: px, y: py },
                            size: tile_size,
                            transform,
                            quad,
                            texture: &tile.texture,
                            src_rect: None,
                            opa: dot_opa,
                            radius: Fixed::ZERO,
                            composite: CompositeMode::SourceOver,
                        });
                    }
                }
                continue;
            }
            if dot_opa == 255 {
                paint.draw(&DrawCommand::Fill {
                    area: strip,
                    transform,
                    quad,
                    color: surface,
                    radius: Fixed::ZERO,
                    opa: 255,
                });
            }
            let first_x = ox + DOT_STEP_PX / 2;
            let first_y = oy + DOT_STEP_PX / 2;
            let start_x = if vx0 > first_x {
                first_x + ((vx0 - first_x + DOT_STEP_PX - 1) / DOT_STEP_PX) * DOT_STEP_PX
            } else {
                first_x
            };
            let start_y = if vy0 > first_y {
                first_y + ((vy0 - first_y + DOT_STEP_PX - 1) / DOT_STEP_PX) * DOT_STEP_PX
            } else {
                first_y
            };
            let mut py = start_y;
            while py < vy1 {
                let mut px = start_x;
                while px < vx1 {
                    paint.draw(&DrawCommand::Fill {
                        area: Rect::new(px, py, 1, 1),
                        transform,
                        quad,
                        color: dot_color,
                        radius: Fixed::ZERO,
                        opa: dot_opa,
                    });
                    px += DOT_STEP_PX;
                }
                py += DOT_STEP_PX;
            }
        }
    });
}

/// Draw one unified 3-layer ambient drop shadow strictly outside `inner_occ`,
/// scaling spread & depth smoothly between `Free` card (`spread <= 8, dy <= 6`,
/// keeping Free flush above the floating Stage Dock) and hardware chassis
/// (`spread <= 12, dy <= 10`).
#[allow(clippy::too_many_arguments)]
fn draw_unified_shadow(
    paint: &mut PaintCtx<'_>,
    shell: Rect,
    radius: Fixed,
    shadow: Color,
    alpha: f32,
    depth_t: f32,
    is_dark: bool,
    raw: Rect,
    inner_occ: Option<Rect>,
) {
    let transform = paint.transform();
    let quad = paint.quad();
    let scale_opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
    let lerp_i = |a: f32, b: f32| -> i32 { (a + (b - a) * depth_t).round() as i32 };
    let layers: [(i32, i32, u8); 3] = if is_dark {
        [
            (lerp_i(8.0, 12.0), lerp_i(6.0, 10.0), 34),
            (lerp_i(5.0, 7.0), lerp_i(4.0, 6.0), 62),
            (lerp_i(2.0, 3.0), lerp_i(1.0, 2.0), 104),
        ]
    } else {
        [
            (lerp_i(8.0, 12.0), lerp_i(6.0, 10.0), 7),
            (lerp_i(5.0, 7.0), lerp_i(4.0, 6.0), 13),
            (lerp_i(2.0, 3.0), lerp_i(1.0, 2.0), 22),
        ]
    };
    for (spread, dy, opa) in layers {
        let final_opa = scale_opa(opa);
        if final_opa == 0 {
            continue;
        }
        let s = Fixed::from_int(spread);
        let area = Rect::new(
            shell.x - s,
            shell.y - s + Fixed::from_int(dy),
            shell.w + s * Fixed::from_int(2),
            shell.h + s * Fixed::from_int(2),
        );
        let eff_r = (radius + s).min(area.w.min(area.h) / 2);
        // For large circular corners (e.g. 4× Watch), `DrawCommand::Border`
        // skips both outside-outer and inside-inner arc spans (~8× fewer pixels
        // than filling the 4 large triangles outside the inscribed square).
        let ring_bw = Fixed::from_int(spread + dy + 4);
        let cmd =
            if eff_r > Fixed::from_int(16) && ring_bw * Fixed::from_int(2) < area.w.min(area.h) {
                DrawCommand::Border {
                    area,
                    transform,
                    quad,
                    color: shadow,
                    width: ring_bw,
                    radius: eff_r,
                    opa: final_opa,
                }
            } else {
                DrawCommand::Fill {
                    area,
                    transform,
                    quad,
                    color: shadow,
                    radius: eff_r,
                    opa: final_opa,
                }
            };
        draw_outside_occ(paint, &cmd, area, raw, inner_occ);
    }
}

/// Draw the unified morphing device chassis (3D lower lip, housing body
/// blending anodized metal ↔ PCB tint, outer edge, inner top specular rim, and
/// recessed `#06080b` glass opening), clipped strictly outside `inner_occ` so
/// zero interior pixels behind the opaque Guest viewport are ever touched.
#[allow(clippy::too_many_arguments)]
fn draw_unified_chassis(
    paint: &mut PaintCtx<'_>,
    shell: Rect,
    dst: Rect,
    shell_radius: Fixed,
    screen_radius: Fixed,
    ring_w: Fixed,
    pcb_t: f32,
    lip_alpha: f32,
    housing_override: Option<(Color, Color)>,
    theme: &Theme,
    alpha: f32,
    raw: Rect,
    inner_occ: Option<Rect>,
) {
    let transform = paint.transform();
    let quad = paint.quad();
    let (housing, lip, edge) = if let Some((h, a)) = housing_override {
        let darken = |c: Color, f: f32| {
            Color::rgb(
                (f32::from(c.r) * f).round().clamp(0.0, 255.0) as u8,
                (f32::from(c.g) * f).round().clamp(0.0, 255.0) as u8,
                (f32::from(c.b) * f).round().clamp(0.0, 255.0) as u8,
            )
        };
        (h, darken(h, 0.72), a)
    } else {
        (
            mix(theme.resolve(CASE_HOUSING), theme.resolve(CASE_PCB), pcb_t),
            theme.resolve(CASE_LIP),
            theme.resolve(CASE_EDGE),
        )
    };
    let hi = theme.resolve(CASE_HIGHLIGHT);
    let glass_col = theme.resolve(CASE_GLASS);
    let is_dark = theme.resolve(CANVAS).r < 128;
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
    let shell_opa = opa(255);
    if shell_opa == 0 {
        return;
    }

    let eff_shell_r = shell_radius.max(Fixed::ZERO).min(shell.w.min(shell.h) / 2);

    // 1. 3D lower chassis thickness lip (fades smoothly to 0 on circular Watch).
    let lip_opa = (f32::from(shell_opa) * lip_alpha.clamp(0.0, 1.0)).round() as u8;
    if lip_opa > 2 {
        let lip_rect = Rect::new(
            shell.x + Fixed::ONE,
            shell.y + Fixed::from_int(4),
            (shell.w - Fixed::from_int(2)).max(Fixed::ONE),
            shell.h,
        );
        let lip_r = eff_shell_r.min(lip_rect.w.min(lip_rect.h) / 2);
        // When `shell` is opaque it hides the upper body of `lip_rect`, so clip
        // strictly to the exposed bottom curve & 4px lower overhang.
        let lip_bounds = if shell_opa == 255 {
            let cut_y = (shell.y + shell.h - eff_shell_r - Fixed::from_int(2)).max(lip_rect.y);
            let h = (lip_rect.y + lip_rect.h - cut_y).max(Fixed::ZERO);
            Rect::new(lip_rect.x, cut_y, lip_rect.w, h)
        } else {
            lip_rect
        };
        let cmd = DrawCommand::Fill {
            area: lip_rect,
            transform,
            quad,
            color: lip,
            radius: lip_r,
            opa: lip_opa,
        };
        draw_outside_occ(paint, &cmd, lip_bounds, raw, inner_occ);
    }

    // 2. Main chassis housing body + crisp 1px edge + inner specular bevel.
    let inset_l = (dst.x - shell.x).max(Fixed::ZERO);
    let inset_r = ((shell.x + shell.w) - (dst.x + dst.w)).max(Fixed::ZERO);
    let inset_t = (dst.y - shell.y).max(Fixed::ZERO);
    let inset_b = ((shell.y + shell.h) - (dst.y + dst.h)).max(Fixed::ZERO);
    let max_inset = inset_l.max(inset_r).max(inset_t).max(inset_b).ceil();
    let shell_ring_bw = max_inset + Fixed::from_int(3);
    let shell_fill = if eff_shell_r > Fixed::from_int(16)
        && max_inset > Fixed::ZERO
        && shell_ring_bw * Fixed::from_int(2) < shell.w.min(shell.h)
    {
        DrawCommand::Border {
            area: shell,
            transform,
            quad,
            color: housing,
            width: shell_ring_bw,
            radius: eff_shell_r,
            opa: shell_opa,
        }
    } else {
        DrawCommand::Fill {
            area: shell,
            transform,
            quad,
            color: housing,
            radius: eff_shell_r,
            opa: shell_opa,
        }
    };
    draw_outside_occ(paint, &shell_fill, shell, raw, inner_occ);

    if let Some(vis_shell) = shell
        .intersect(&raw)
        .and_then(|r| r.intersect(&paint.clip()))
    {
        let edge_cmd = DrawCommand::Border {
            area: shell,
            transform,
            quad,
            color: edge,
            width: Fixed::ONE,
            radius: eff_shell_r,
            opa: opa(238),
        };
        paint.draw_clipped(&edge_cmd, vis_shell);

        let inner = Rect::new(
            shell.x + Fixed::ONE,
            shell.y + Fixed::ONE,
            (shell.w - Fixed::from_int(2)).max(Fixed::ONE),
            (shell.h - Fixed::from_int(2)).max(Fixed::ONE),
        );
        let hi_cmd = DrawCommand::Border {
            area: inner,
            transform,
            quad,
            color: hi,
            width: Fixed::ONE,
            radius: (eff_shell_r - Fixed::ONE).max(Fixed::ZERO),
            opa: opa(if is_dark { 54 } else { 165 }),
        };
        paint.draw_clipped(&hi_cmd, vis_shell);
    }

    // 3. Recessed `#06080b` glass opening right behind the Guest screen.
    let ring = ring_w.round().max(Fixed::ZERO);
    if ring > Fixed::ZERO {
        let glass = Rect::new(
            dst.x - ring,
            dst.y - ring,
            dst.w + ring * Fixed::from_int(2),
            dst.h + ring * Fixed::from_int(2),
        );
        let gr = (screen_radius + ring).min(glass.w.min(glass.h) / 2);
        let glass_bw = (ring + Fixed::from_int(3)).ceil();
        let glass_cmd =
            if gr > Fixed::from_int(16) && glass_bw * Fixed::from_int(2) < glass.w.min(glass.h) {
                DrawCommand::Border {
                    area: glass,
                    transform,
                    quad,
                    color: glass_col,
                    width: glass_bw,
                    radius: gr,
                    opa: shell_opa,
                }
            } else {
                DrawCommand::Fill {
                    area: glass,
                    transform,
                    quad,
                    color: glass_col,
                    radius: gr,
                    opa: shell_opa,
                }
            };
        draw_outside_occ(paint, &glass_cmd, glass, raw, inner_occ);

        let rim = Rect::new(
            glass.x - Fixed::ONE,
            glass.y - Fixed::ONE,
            glass.w + Fixed::from_int(2),
            glass.h + Fixed::from_int(2),
        );
        if let Some(vis_rim) = rim.intersect(&raw).and_then(|r| r.intersect(&paint.clip())) {
            let rim_cmd = DrawCommand::Border {
                area: rim,
                transform,
                quad,
                color: hi,
                width: Fixed::ONE,
                radius: (gr + Fixed::ONE).min(rim.w.min(rim.h) / 2),
                opa: opa(46),
            };
            paint.draw_clipped(&rim_cmd, vis_rim);
        }
    }
}

/// Draw the clean Studio artboard card outline (`Free` / `Custom`) plus subtle
/// corner registration ticks when in arbitrary locked `Custom` mode.
fn draw_free_or_custom_card(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    screen_radius: Fixed,
    theme: &Theme,
    free_alpha: f32,
    ticks_alpha: f32,
    raw: Rect,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let outline = theme.resolve(BORDER);
    let muted = theme.resolve(MUTED);
    let opa = |base: u8, factor: f32| -> u8 {
        (f32::from(base) * factor).round().clamp(0.0, 255.0) as u8
    };

    let frame = Rect::new(
        dst.x - Fixed::ONE,
        dst.y - Fixed::ONE,
        dst.w + Fixed::from_int(2),
        dst.h + Fixed::from_int(2),
    );
    if let Some(vis_frame) = frame.intersect(&raw).and_then(|r| r.intersect(&clip)) {
        let card_r = if screen_radius > Fixed::ZERO {
            (screen_radius + Fixed::ONE).min(frame.w.min(frame.h) / 2)
        } else {
            Fixed::from_int(2)
        };
        paint.draw_clipped(
            &DrawCommand::Border {
                area: frame,
                transform,
                quad,
                color: outline,
                width: Fixed::ONE,
                radius: card_r,
                opa: opa(255, free_alpha),
            },
            vis_frame,
        );
    }

    if ticks_alpha > 0.02 {
        let tick_len = Fixed::from_int(6);
        let gap = Fixed::from_int(5);
        let ticks_bounds = Rect::new(
            dst.x - gap - tick_len,
            dst.y - gap - tick_len,
            dst.w + (gap + tick_len) * Fixed::from_int(2),
            dst.h + (gap + tick_len) * Fixed::from_int(2),
        );
        if ticks_bounds.intersect(&clip).is_some() {
            let tick_color = mix(outline, muted, 0.40);
            let (x_l, x_r, y_t, y_b) = (dst.x, dst.x + dst.w, dst.y, dst.y + dst.h);
            let tick_opa = opa(104, ticks_alpha);
            for area in [
                Rect::new(x_l - gap - tick_len, y_t - Fixed::ONE, tick_len, Fixed::ONE),
                Rect::new(x_l - Fixed::ONE, y_t - gap - tick_len, Fixed::ONE, tick_len),
                Rect::new(x_r + gap, y_t - Fixed::ONE, tick_len, Fixed::ONE),
                Rect::new(x_r, y_t - gap - tick_len, Fixed::ONE, tick_len),
                Rect::new(x_l - gap - tick_len, y_b, tick_len, Fixed::ONE),
                Rect::new(x_l - Fixed::ONE, y_b + gap, Fixed::ONE, tick_len),
                Rect::new(x_r + gap, y_b, tick_len, Fixed::ONE),
                Rect::new(x_r, y_b + gap, Fixed::ONE, tick_len),
            ] {
                if let Some(vis) = area.intersect(&raw).and_then(|r| r.intersect(&clip)) {
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area,
                            transform,
                            quad,
                            color: tick_color,
                            radius: Fixed::ZERO,
                            opa: tick_opa,
                        },
                        vis,
                    );
                }
            }
        }
    }
}

/// Shape the raw `FITTINGS_FADE` (`0..1`, `480ms`) value into choreographed
/// dissolve / delayed-emerge opacity matching Web `MirvmDeviceFrame.vue`:
/// - Outgoing fittings dissolve rapidly in the first ~150ms (`1.0 -> 0.66`).
/// - Incoming fittings wait while the chassis morphs, then bloom cleanly over
///   `~245..480ms` (`0.54 -> 1.0`).
#[inline]
fn choreographed_fittings_alpha(raw: f32, is_incoming: bool) -> f32 {
    if is_incoming {
        ((raw - 0.54) / 0.46).clamp(0.0, 1.0)
    } else {
        ((raw - 0.66) / 0.34).clamp(0.0, 1.0)
    }
}

#[mirui::view(component = StageBezelView, name = "StageBezelView", priority = 50)]
pub(crate) fn stage_bezel_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let bezel_alpha = comp.bezel_alpha.to_f32().clamp(0.0, 1.0);
    if bezel_alpha <= 0.02 {
        return;
    }
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let raw = paint.rect();
    let pad_l = comp.pad_l.max(Fixed::ZERO);
    let pad_t = comp.pad_t.max(Fixed::ZERO);
    let pad_r = comp.pad_r.max(Fixed::ZERO);
    let pad_b = comp.pad_b.max(Fixed::ZERO);
    let dst = snap_stage_rect(Rect::new(
        raw.x + pad_l,
        raw.y + pad_t,
        (raw.w - pad_l - pad_r).max(Fixed::ONE),
        (raw.h - pad_t - pad_b).max(Fixed::ONE),
    ));
    let clip = paint.clip();

    let (has_frame, in_explode_3d, target_w, target_h, resize_hold) = {
        let st = shared.borrow();
        (
            st.frame.is_some(),
            st.explode_3d,
            st.stage_target_rect
                .w
                .round()
                .to_int()
                .clamp(1, u16::MAX as i32) as u16,
            st.stage_target_rect
                .h
                .round()
                .to_int()
                .clamp(1, u16::MAX as i32) as u16,
            st.resize_art_hold_ns > 0,
        )
    };
    let occlude_screen = has_frame && !in_explode_3d;
    if occlude_screen && rect_inside_rounded_rect(clip, dst, comp.screen_radius) {
        return;
    }
    let inner_occ = if occlude_screen {
        opaque_inner_rect(dst, comp.screen_radius)
    } else {
        None
    };

    let raw_shell_alpha = comp.shell_alpha.to_f32().clamp(0.0, 1.0);
    let shell_alpha = raw_shell_alpha * bezel_alpha;
    let free_alpha = comp.free_alpha.to_f32().clamp(0.0, 1.0) * bezel_alpha;
    let ticks_alpha = comp.custom_ticks_alpha.to_f32().clamp(0.0, 1.0) * bezel_alpha;

    let shell = Rect::new(
        (dst.x - comp.inset_l).round(),
        (dst.y - comp.inset_t).round(),
        (dst.w + comp.inset_l + comp.inset_r)
            .round()
            .max(Fixed::ONE),
        (dst.h + comp.inset_t + comp.inset_b)
            .round()
            .max(Fixed::ONE),
    );

    // Layer 1a: Single unified 3-layer ambient shadow (zero interior overdraw).
    let shadow_alpha = (shell_alpha + free_alpha * 0.65).clamp(0.0, 1.0);
    if shadow_alpha > 0.01 {
        let eff_shadow_r = comp
            .shell_radius
            .max(Fixed::from_int(2))
            .min(shell.w.min(shell.h) / 2);
        let is_dark = theme.resolve(CANVAS).r < 128;
        draw_unified_shadow(
            paint,
            shell,
            eff_shadow_r,
            theme.resolve(SHADOW),
            shadow_alpha,
            raw_shell_alpha,
            is_dark,
            raw,
            inner_occ,
        );
    }

    // Layer 1b: Unified morphing chassis / Studio card border (zero interior overdraw).
    if free_alpha > 0.01 {
        draw_free_or_custom_card(
            paint,
            dst,
            comp.screen_radius,
            &theme,
            free_alpha,
            ticks_alpha,
            raw,
        );
    }

    if shell_alpha > 0.01 {
        let housing_override = if comp.frame_kind == StageFrameKind::LiveDevice {
            shared
                .borrow()
                .session
                .synced_device()
                .filter(|dev| dev.shell_housing_rgba[3] > 0)
                .map(|dev| {
                    let h = Color::rgb(
                        dev.shell_housing_rgba[0],
                        dev.shell_housing_rgba[1],
                        dev.shell_housing_rgba[2],
                    );
                    let a = if dev.shell_accent_rgba[3] > 0 {
                        Color::rgb(
                            dev.shell_accent_rgba[0],
                            dev.shell_accent_rgba[1],
                            dev.shell_accent_rgba[2],
                        )
                    } else {
                        theme.resolve(CASE_EDGE)
                    };
                    (h, a)
                })
        } else {
            None
        };
        draw_unified_chassis(
            paint,
            shell,
            dst,
            comp.shell_radius,
            comp.screen_radius,
            comp.ring_w,
            comp.pcb_t.to_f32().clamp(0.0, 1.0),
            comp.lip_alpha.to_f32().clamp(0.0, 1.0),
            housing_override,
            &theme,
            shell_alpha,
            raw,
            inner_occ,
        );
    }

    // Layer 2: Choreographed cached HiDPI hardware fittings (zero interior overdraw).
    let dpr = paint.output_scale().round().to_int().clamp(1, 2) as u8;
    let pal = DevicePalette::from_theme(&theme);
    let transform = paint.transform();
    let quad = paint.quad();

    let fittings = [
        (StageFrameKind::Compact, comp.compact_alpha.to_f32()),
        (StageFrameKind::Watch, comp.watch_alpha.to_f32()),
        (StageFrameKind::Handheld, comp.handheld_alpha.to_f32()),
        (StageFrameKind::Bar, comp.bar_alpha.to_f32()),
    ];

    for (kind, raw_alpha) in fittings {
        let is_incoming = kind == comp.frame_kind;
        let vis_alpha = choreographed_fittings_alpha(raw_alpha, is_incoming) * bezel_alpha;
        if vis_alpha <= 0.004 {
            continue;
        }
        let policy = if !is_incoming {
            ArtCachePolicy::ReuseOnly
        } else if resize_hold {
            ArtCachePolicy::ReuseIfCached
        } else {
            ArtCachePolicy::Exact
        };
        with_device_art(kind, target_w, target_h, dpr, pal, policy, |art| {
            let ref_w = f32::from(art.ref_w.max(1));
            let ref_h = f32::from(art.ref_h.max(1));
            let art_geom = kind.chassis_geometry(ref_w, ref_h);
            let art_il = art_geom.inset_l.to_f32();
            let art_it = art_geom.inset_t.to_f32();
            let art_ir = art_geom.inset_r.to_f32();
            let art_ib = art_geom.inset_b.to_f32();
            let art_shell_w = (ref_w + art_il + art_ir).max(1.0);
            let art_shell_h = (ref_h + art_it + art_ib).max(1.0);
            let exact_fit = (dst.w.to_f32() - ref_w).abs() < 0.5
                && (dst.h.to_f32() - ref_h).abs() < 0.5
                && (shell.w.to_f32() - art_shell_w).abs() < 1.0
                && (shell.h.to_f32() - art_shell_h).abs() < 1.0;

            let (pos_x, pos_y, draw_w, draw_h, eff_alpha) = if exact_fit {
                (
                    dst.x.to_f32() - art.pad_l,
                    dst.y.to_f32() - art.pad_t,
                    art.logical_w,
                    art.logical_h,
                    vis_alpha,
                )
            } else {
                let sx = shell.w.to_f32() / art_shell_w;
                let sy = shell.h.to_f32() / art_shell_h;
                // On large scale-ratio jumps (e.g. Dev Module -> full-window Free),
                // fade outgoing hardware smoothly before it stretches huge so we
                // never pay for multi-megapixel non-1:1 alpha-blended `blit_dda`.
                let stretch_fade = if !is_incoming {
                    let stretch = sx.max(1.0 / sx.max(0.05)).max(sy).max(1.0 / sy.max(0.05));
                    (1.0 - (stretch - 1.12) / 0.30).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                (
                    shell.x.to_f32() - (art.pad_l - art_il) * sx,
                    shell.y.to_f32() - (art.pad_t - art_it) * sy,
                    art.logical_w * sx,
                    art.logical_h * sy,
                    vis_alpha * stretch_fade,
                )
            };
            let opa = (eff_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
            if opa == 0 {
                return;
            }
            let art_rect = Rect::new(
                Fixed::from_f32(pos_x.round()),
                Fixed::from_f32(pos_y.round()),
                Fixed::from_f32(draw_w.round().max(1.0)),
                Fixed::from_f32(draw_h.round().max(1.0)),
            );
            let cmd = DrawCommand::Blit {
                pos: Point {
                    x: art_rect.x,
                    y: art_rect.y,
                },
                size: Point {
                    x: art_rect.w,
                    y: art_rect.h,
                },
                transform,
                quad,
                texture: &art.texture,
                src_rect: None,
                opa,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            };
            draw_outside_occ(paint, &cmd, art_rect, raw, inner_occ);
        });
    }
}

#[mirui::view(component = GuestViewportView, name = "GuestViewportView", priority = 50)]
pub(crate) fn guest_viewport_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.rev;
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let dst = snap_stage_rect(paint.rect());
    let state = shared.borrow();

    if let Some(frame) = state.frame.as_ref() {
        paint.draw(&DrawCommand::Blit {
            pos: Point { x: dst.x, y: dst.y },
            size: Point { x: dst.w, y: dst.h },
            transform: paint.transform(),
            quad: paint.quad(),
            texture: frame.texture(),
            src_rect: None,
            opa: 255,
            radius: comp.screen_radius,
            composite: CompositeMode::SourceOver,
        });
    }

    let (gw, gh) = state.session.logical_size();
    let sx = dst.w.to_f32() / f32::from(gw.max(1));
    let sy = dst.h.to_f32() / f32::from(gh.max(1));
    let transform = paint.transform();
    let quad = paint.quad();

    // 1. Physical straight-edge cover-glass bezel occlusion (`screen_insets`).
    let si = state.session.physical().screen_insets;
    if (si[0] | si[1] | si[2] | si[3]) > 0 {
        let glass = Color::rgb(6, 8, 11);
        let top_h = Fixed::from_f32((f32::from(si[0]) * sy).round());
        let right_w = Fixed::from_f32((f32::from(si[1]) * sx).round());
        let bot_h = Fixed::from_f32((f32::from(si[2]) * sy).round());
        let left_w = Fixed::from_f32((f32::from(si[3]) * sx).round());
        let radius = comp.screen_radius.max(Fixed::ZERO);
        if radius > Fixed::ZERO {
            // Draw uniform perimeter overhang with a rounded border matching `screen_radius`
            // so rectangular bands never spill across curved corners onto the housing.
            let min_band = top_h.min(right_w).min(bot_h).min(left_w);
            if min_band > Fixed::ZERO {
                paint.draw(&DrawCommand::Border {
                    area: dst,
                    transform,
                    quad,
                    color: glass,
                    width: min_band,
                    radius,
                    opa: 235,
                });
            }
            let trim_x = radius.min(dst.w / 2);
            let trim_y = radius.min(dst.h / 2);
            let extra_bands = [
                (
                    top_h > min_band,
                    Rect::new(
                        dst.x + trim_x,
                        dst.y + min_band,
                        (dst.w - trim_x * Fixed::from_int(2)).max(Fixed::ZERO),
                        top_h - min_band,
                    ),
                ),
                (
                    bot_h > min_band,
                    Rect::new(
                        dst.x + trim_x,
                        dst.y + dst.h - bot_h,
                        (dst.w - trim_x * Fixed::from_int(2)).max(Fixed::ZERO),
                        bot_h - min_band,
                    ),
                ),
                (
                    left_w > min_band,
                    Rect::new(
                        dst.x + min_band,
                        dst.y + trim_y,
                        left_w - min_band,
                        (dst.h - trim_y * Fixed::from_int(2)).max(Fixed::ZERO),
                    ),
                ),
                (
                    right_w > min_band,
                    Rect::new(
                        dst.x + dst.w - right_w,
                        dst.y + trim_y,
                        right_w - min_band,
                        (dst.h - trim_y * Fixed::from_int(2)).max(Fixed::ZERO),
                    ),
                ),
            ];
            for (active, band) in extra_bands {
                if active && band.w > Fixed::ZERO && band.h > Fixed::ZERO {
                    paint.draw(&DrawCommand::Fill {
                        area: band,
                        transform,
                        quad,
                        color: glass,
                        radius: Fixed::ZERO,
                        opa: 235,
                    });
                }
            }
        } else {
            for band in [
                Rect::new(dst.x, dst.y, dst.w, top_h),
                Rect::new(dst.x, dst.y + dst.h - bot_h, dst.w, bot_h),
                Rect::new(
                    dst.x,
                    dst.y + top_h,
                    left_w,
                    (dst.h - top_h - bot_h).max(Fixed::ZERO),
                ),
                Rect::new(
                    dst.x + dst.w - right_w,
                    dst.y + top_h,
                    right_w,
                    (dst.h - top_h - bot_h).max(Fixed::ZERO),
                ),
            ] {
                if band.w > Fixed::ZERO && band.h > Fixed::ZERO {
                    paint.draw(&DrawCommand::Fill {
                        area: band,
                        transform,
                        quad,
                        color: glass,
                        radius: Fixed::ZERO,
                        opa: 235,
                    });
                }
            }
        }
    }

    // 2. Optional Safe-Area guide overlay (`U` shortcut or Device popover toggle).
    if state.show_safe_area {
        let safe = state.session.effective_safe_insets();
        if (safe[0] | safe[1] | safe[2] | safe[3]) > 0 {
            let l = f32::from(safe[3]) * sx;
            let t = f32::from(safe[0]) * sy;
            let r = f32::from(safe[1]) * sx;
            let b = f32::from(safe[2]) * sy;
            let sw = (dst.w.to_f32() - l - r).max(1.0);
            let sh = (dst.h.to_f32() - t - b).max(1.0);
            let guide = Rect::new(
                Fixed::from_f32(dst.x.to_f32() + l),
                Fixed::from_f32(dst.y.to_f32() + t),
                Fixed::from_f32(sw),
                Fixed::from_f32(sh),
            );
            let ok = theme.resolve(OK);
            paint.draw(&DrawCommand::Fill {
                area: guide,
                transform,
                quad,
                color: ok,
                radius: Fixed::from_int(3),
                opa: 18,
            });
            paint.draw(&DrawCommand::Border {
                area: guide,
                transform,
                quad,
                color: ok,
                width: Fixed::ONE,
                radius: Fixed::from_int(3),
                opa: 195,
            });
        }
    }

    // 3. 2D X-Ray layout overlay (`X` shortcut, or fallback when Live Device has no framebuffer).
    if state.xray_2d
        || (state.session.is_live_device_mirror() && !state.session.has_live_framebuffer())
    {
        const XRAY_PALETTE: [Color; 5] = [
            Color::rgb(99, 102, 241),
            Color::rgb(56, 189, 248),
            Color::rgb(16, 185, 129),
            Color::rgb(245, 158, 11),
            Color::rgb(236, 72, 153),
        ];
        let hovered_id = state.xray_hovered_entity;
        let selected_id = state.xray_selected_entity;
        let primary = theme.resolve(PRIMARY);
        let sky = theme.resolve(INFO);
        for node in state.session.inspect_nodes() {
            let nx = dst.x.to_f32() + f32::from(node.x) * sx;
            let ny = dst.y.to_f32() + f32::from(node.y) * sy;
            let nw = (f32::from(node.w) * sx).max(1.0);
            let nh = (f32::from(node.h) * sy).max(1.0);
            let box_rect = Rect::new(
                Fixed::from_f32(nx),
                Fixed::from_f32(ny),
                Fixed::from_f32(nw),
                Fixed::from_f32(nh),
            );
            let is_sel = selected_id == Some(node.entity_id);
            let is_hov = hovered_id == Some(node.entity_id);
            let col = if is_sel {
                primary
            } else if is_hov {
                sky
            } else {
                XRAY_PALETTE[(usize::from(node.depth.saturating_sub(1))) % XRAY_PALETTE.len()]
            };
            if is_sel || is_hov {
                paint.draw(&DrawCommand::Fill {
                    area: box_rect,
                    transform,
                    quad,
                    color: col,
                    radius: Fixed::ZERO,
                    opa: if is_sel { 44 } else { 32 },
                });
            }
            paint.draw(&DrawCommand::Border {
                area: box_rect,
                transform,
                quad,
                color: col,
                width: if is_sel || is_hov {
                    Fixed::from_f32(1.5)
                } else {
                    Fixed::ONE
                },
                radius: Fixed::ZERO,
                opa: if is_sel || is_hov { 235 } else { 115 },
            });
        }
    }

    // Crisp 1px pixel-boundary grid & active pixel cell highlight when zoomed >= 3×.
    if comp.pixel_grid && state.pixel_grid {
        let (gw, gh) = state.session.logical_size();
        draw_pixel_grid(paint, dst, gw, gh, theme.resolve(INK), 26);

        let px_w = dst.w.to_f32() / f32::from(gw.max(1));
        let px_h = dst.h.to_f32() / f32::from(gh.max(1));
        if let Some((gx, gy, _, _, _)) = state.eyedropper
            && px_w >= 2.0
            && px_h >= 2.0
        {
            let cx = dst.x.to_f32() + (f32::from(gx) * px_w).floor();
            let cy = dst.y.to_f32() + (f32::from(gy) * px_h).floor();
            let cell = Rect::new(
                Fixed::from_f32(cx),
                Fixed::from_f32(cy),
                Fixed::from_f32(px_w.ceil().max(2.0)),
                Fixed::from_f32(px_h.ceil().max(2.0)),
            );
            if cell.intersect(&paint.clip()).is_some() {
                paint.draw(&DrawCommand::Border {
                    area: cell,
                    transform: paint.transform(),
                    quad: paint.quad(),
                    color: theme.resolve(INFO),
                    width: Fixed::ONE,
                    radius: Fixed::ZERO,
                    opa: 220,
                });
            }
        }
    }
}

#[mirui::view(
    component = PreviewTileThumbView,
    name = "PreviewTileThumbView",
    priority = 50
)]
pub(crate) fn preview_tile_thumb_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.rev;
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = snap_stage_rect(paint.rect());
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let transform = paint.transform();
    let quad = paint.quad();

    // Recessed preview thumbnail well matching Web `.mv-matrix-card` ground.
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform,
        quad,
        color: theme.resolve(WELL),
        radius: Fixed::from_int(7),
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform,
        quad,
        color: theme.resolve(RULE),
        width: Fixed::ONE,
        radius: Fixed::from_int(7),
        opa: 255,
    });

    let st = shared.borrow();
    let Some(tile) = st.matrix_tiles.iter().find(|t| t.index == comp.index) else {
        return;
    };
    let pad = Fixed::from_int(8);
    let inner_w = (rect.w - pad * Fixed::from_int(2)).to_f32().max(1.0);
    let inner_h = (rect.h - pad * Fixed::from_int(2)).to_f32().max(1.0);
    let src_w = f32::from(tile.width.max(1));
    let src_h = f32::from(tile.height.max(1));
    let scale = (inner_w / src_w).min(inner_h / src_h).min(2.0);
    let draw_w = (src_w * scale).round().max(1.0);
    let draw_h = (src_h * scale).round().max(1.0);
    let draw_x = (rect.x.to_f32() + (rect.w.to_f32() - draw_w) * 0.5).round();
    let draw_y = (rect.y.to_f32() + (rect.h.to_f32() - draw_h) * 0.5).round();
    let frame = Rect::new(
        Fixed::from_f32(draw_x - 1.0),
        Fixed::from_f32(draw_y - 1.0),
        Fixed::from_f32(draw_w + 2.0),
        Fixed::from_f32(draw_h + 2.0),
    );
    paint.draw(&DrawCommand::Blit {
        pos: Point {
            x: Fixed::from_f32(draw_x),
            y: Fixed::from_f32(draw_y),
        },
        size: Point {
            x: Fixed::from_f32(draw_w),
            y: Fixed::from_f32(draw_h),
        },
        transform,
        quad,
        texture: &tile.texture,
        src_rect: None,
        opa: 255,
        radius: Fixed::from_int(3),
        composite: CompositeMode::SourceOver,
    });
    paint.draw(&DrawCommand::Border {
        area: frame,
        transform,
        quad,
        color: theme.resolve(BORDER),
        width: Fixed::ONE,
        radius: Fixed::from_int(4),
        opa: 180,
    });
}
