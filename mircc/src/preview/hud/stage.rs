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

use super::device_art::{DevicePalette, with_device_art};
use super::state::SharedHostState;
use super::style::{
    BORDER, CANVAS, CASE_EDGE, CASE_GLASS, CASE_HIGHLIGHT, CASE_HOUSING, CASE_LIP, CASE_PCB, INFO,
    INK, MUTED, RULE, SHADOW, STAGE_DOT, WELL,
};

/// Fixed padding enclosing every [`StageFrameKind`] enclosure, hardware
/// protrusion (watch straps, crown, handheld grips & shoulders, compact bottom
/// chin & USB-C port), and ambient drop shadow—even at maximum scale clamp and
/// mid-flight morph transitions—guaranteeing [`StageBezelView`] never paints
/// outside its own `PaintedCoverage` bounds.
pub(crate) const BEZEL_PAD_L: i32 = 116;
pub(crate) const BEZEL_PAD_T: i32 = 114;
pub(crate) const BEZEL_PAD_R: i32 = 116;
pub(crate) const BEZEL_PAD_B: i32 = 114;

/// Hardware-agnostic abstract viewport form factor selectable from the
/// floating stage dock (no vendor/chip branding).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageFrameKind {
    #[default]
    Free,
    /// Compact development module display (`160×80`).
    Compact,
    /// Circular dial display (`240×240`) with round screen clip & side crown.
    Watch,
    /// Landscape handheld enclosure (`320×240`) with ergonomic control silhouettes.
    Handheld,
    /// Wide bar instrument strip (`480×160`) with side acoustic grilles.
    Bar,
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
    /// Fixed slot index (`0..5`) inside the floating dock's 5-icon device picker,
    /// or `None` when using custom locked dimensions.
    pub const fn picker_index(self) -> Option<usize> {
        match self {
            Self::Free => Some(0),
            Self::Compact => Some(1),
            Self::Watch => Some(2),
            Self::Handheld => Some(3),
            Self::Bar => Some(4),
            Self::Custom => None,
        }
    }

    /// Logical preset `(width, height)` for the four locked form factors.
    pub const fn preset_size(self) -> Option<(u16, u16)> {
        match self {
            Self::Compact => Some((160, 80)),
            Self::Watch => Some((240, 240)),
            Self::Handheld => Some((320, 240)),
            Self::Bar => Some((480, 160)),
            Self::Free | Self::Custom => None,
        }
    }

    /// Match a preset `(w, h)` back to its form factor, falling back to `Custom`.
    pub const fn from_preset_size(w: u16, h: u16) -> Self {
        match (w, h) {
            (160, 80) => Self::Compact,
            (240, 240) => Self::Watch,
            (320, 240) => Self::Handheld,
            (480, 160) => Self::Bar,
            _ => Self::Custom,
        }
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
                let s = (vis_w / 160.0).clamp(0.85, 1.35);
                let side = (14.0 * s).round();
                let top = (14.0 * s).round();
                let bot = (50.0 * s).round();
                ChassisGeometry {
                    inset_l: f(side),
                    inset_t: f(top),
                    inset_r: f(side),
                    inset_b: f(bot),
                    clearance_l: Fixed::ZERO,
                    clearance_t: Fixed::ZERO,
                    clearance_r: Fixed::ZERO,
                    clearance_b: f((7.0 * s).ceil()),
                    shell_radius: f((9.0 * s).round()),
                    screen_radius: Fixed::ZERO,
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

    /// Screen blit corner radius (`vis_w / 2` for `Watch`, `5..9` for `Handheld`/`Bar`).
    pub(crate) fn screen_radius(self, vis_w: f32, vis_h: f32) -> Fixed {
        self.chassis_geometry(vis_w, vis_h).screen_radius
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

#[inline]
fn clip_inside_rect(clip: Rect, outer: Rect) -> bool {
    clip.x >= outer.x
        && clip.y >= outer.y
        && clip.x + clip.w <= outer.x + outer.w
        && clip.y + clip.h <= outer.y + outer.h
}

/// Largest axis-aligned rectangle guaranteed 100% covered by an opaque rounded
/// rectangle `(dst, corner_radius)`. For corner radius `r`, the circle crosses
/// the 45° diagonal at `r * (1 - 1/sqrt(2)) ≈ 0.293 * r`, so insetting by
/// `(r * 0.32).ceil()` stays safely inside with zero corner artifacts.
fn opaque_inner_rect(dst: Rect, corner_radius: Fixed) -> Option<Rect> {
    let r = corner_radius
        .to_f32()
        .max(0.0)
        .min(dst.w.min(dst.h).to_f32() * 0.5);
    let pad = if r <= 0.5 {
        0.0
    } else {
        (r * 0.32).ceil() + 1.0
    };
    let w = dst.w.to_f32() - pad * 2.0;
    let h = dst.h.to_f32() - pad * 2.0;
    (w > 4.0 && h > 4.0).then(|| {
        Rect::new(
            Fixed::from_f32(dst.x.to_f32() + pad),
            Fixed::from_f32(dst.y.to_f32() + pad),
            Fixed::from_f32(w),
            Fixed::from_f32(h),
        )
    })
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

    // Subtract the guaranteed-opaque interior of `GuestViewportView` when settled
    // so steady-state Guest frames skip 100% of background dot-grid drawing.
    // During morph transitions (`guest_rect != stage_target_rect`), repaint the
    // full dirty clip via the cached 160×160 tile so rounded/shrinking edges
    // never leave stale pixels behind.
    let occluder = {
        let st = shared.borrow();
        if st.preview_matrix_open || st.frame.is_none() {
            None
        } else if st.session.is_asset_mode() {
            Some(rect)
        } else if st.guest_rect == st.stage_target_rect && st.frame_kind != StageFrameKind::Watch {
            let sr = st
                .frame_kind
                .screen_radius(st.guest_rect.w.to_f32(), st.guest_rect.h.to_f32());
            opaque_inner_rect(st.guest_rect, sr)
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

fn draw_rect_shadow(
    paint: &mut PaintCtx<'_>,
    shell: Rect,
    radius: Fixed,
    shadow: Color,
    alpha: f32,
    is_dark: bool,
    hollow: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let scale_opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
    let layers: [(i32, i32, i32, u8); 4] = if is_dark {
        [
            (14, 12, 26, 26),
            (9, 8, 18, 46),
            (5, 4, 11, 74),
            (2, 2, 6, 112),
        ]
    } else {
        [
            (14, 12, 26, 5),
            (9, 8, 18, 9),
            (5, 4, 11, 14),
            (2, 2, 6, 22),
        ]
    };
    for (spread, dy, bw, opa) in layers {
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
        if area.intersect(&clip).is_some() {
            let eff_r = (radius + s).min(area.w.min(area.h) / 2);
            if hollow && Fixed::from_int(bw * 2) < area.w.min(area.h) {
                paint.draw(&DrawCommand::Border {
                    area,
                    transform,
                    quad,
                    color: shadow,
                    width: Fixed::from_int(bw),
                    radius: eff_r,
                    opa: final_opa,
                });
            } else {
                paint.draw(&DrawCommand::Fill {
                    area,
                    transform,
                    quad,
                    color: shadow,
                    radius: eff_r,
                    opa: final_opa,
                });
            }
        }
    }
}

/// Draw the unified morphing device chassis (ambient shadow, 3D lower lip,
/// housing body blending anodized metal ↔ PCB tint, outer edge, inner top
/// specular rim, and recessed `#06080b` glass opening).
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
    theme: &Theme,
    alpha: f32,
    hollow: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let housing = mix(theme.resolve(CASE_HOUSING), theme.resolve(CASE_PCB), pcb_t);
    let lip = theme.resolve(CASE_LIP);
    let edge = theme.resolve(CASE_EDGE);
    let hi = theme.resolve(CASE_HIGHLIGHT);
    let glass_col = theme.resolve(CASE_GLASS);
    let shadow = theme.resolve(SHADOW);
    let is_dark = theme.resolve(CANVAS).r < 128;
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
    let shell_opa = opa(255);
    if shell_opa == 0 {
        return;
    }

    let eff_shell_r = shell_radius.max(Fixed::ZERO).min(shell.w.min(shell.h) / 2);

    // 1. Soft multi-step ambient drop shadow under the morphing chassis.
    draw_rect_shadow(paint, shell, eff_shell_r, shadow, alpha, is_dark, hollow);

    // 2. 3D lower chassis thickness lip (fades smoothly to 0 on circular Watch).
    let lip_opa = (f32::from(shell_opa) * lip_alpha.clamp(0.0, 1.0)).round() as u8;
    if lip_opa > 2 {
        let lip_rect = Rect::new(
            shell.x + Fixed::ONE,
            shell.y + Fixed::from_int(4),
            (shell.w - Fixed::from_int(2)).max(Fixed::ONE),
            shell.h,
        );
        if lip_rect.intersect(&clip).is_some() {
            let lip_r = eff_shell_r.min(lip_rect.w.min(lip_rect.h) / 2);
            let lip_bw = lip_r.ceil().max(Fixed::from_int(10));
            if hollow
                && shell_opa == 255
                && lip_bw * Fixed::from_int(2) < lip_rect.w.min(lip_rect.h)
            {
                paint.draw(&DrawCommand::Border {
                    area: lip_rect,
                    transform,
                    quad,
                    color: lip,
                    width: lip_bw,
                    radius: lip_r,
                    opa: lip_opa,
                });
            } else {
                paint.draw(&DrawCommand::Fill {
                    area: lip_rect,
                    transform,
                    quad,
                    color: lip,
                    radius: lip_r,
                    opa: lip_opa,
                });
            }
        }
    }

    // 3. Main chassis housing body + crisp 1px edge + inner specular bevel.
    if shell.intersect(&clip).is_some() {
        let inset_l = (dst.x - shell.x).max(Fixed::ZERO);
        let inset_r = ((shell.x + shell.w) - (dst.x + dst.w)).max(Fixed::ZERO);
        let inset_t = (dst.y - shell.y).max(Fixed::ZERO);
        let inset_b = ((shell.y + shell.h) - (dst.y + dst.h)).max(Fixed::ZERO);
        let max_inset = inset_l.max(inset_r).max(inset_t).max(inset_b).ceil();
        if hollow
            && shell_opa == 255
            && max_inset > Fixed::ZERO
            && max_inset * Fixed::from_int(2) < shell.w.min(shell.h)
        {
            paint.draw(&DrawCommand::Border {
                area: shell,
                transform,
                quad,
                color: housing,
                width: max_inset + Fixed::from_int(2),
                radius: eff_shell_r,
                opa: shell_opa,
            });
        } else {
            paint.draw(&DrawCommand::Fill {
                area: shell,
                transform,
                quad,
                color: housing,
                radius: eff_shell_r,
                opa: shell_opa,
            });
        }
        paint.draw(&DrawCommand::Border {
            area: shell,
            transform,
            quad,
            color: edge,
            width: Fixed::ONE,
            radius: eff_shell_r,
            opa: opa(238),
        });
        let inner = Rect::new(
            shell.x + Fixed::ONE,
            shell.y + Fixed::ONE,
            (shell.w - Fixed::from_int(2)).max(Fixed::ONE),
            (shell.h - Fixed::from_int(2)).max(Fixed::ONE),
        );
        paint.draw(&DrawCommand::Border {
            area: inner,
            transform,
            quad,
            color: hi,
            width: Fixed::ONE,
            radius: (eff_shell_r - Fixed::ONE).max(Fixed::ZERO),
            opa: opa(if is_dark { 54 } else { 165 }),
        });
    }

    // 4. Recessed `#06080b` glass opening right behind the Guest screen.
    let ring = ring_w.round().max(Fixed::ZERO);
    if ring > Fixed::ZERO {
        let glass = Rect::new(
            dst.x - ring,
            dst.y - ring,
            dst.w + ring * Fixed::from_int(2),
            dst.h + ring * Fixed::from_int(2),
        );
        if glass.intersect(&clip).is_some() {
            let gr = (screen_radius + ring).min(glass.w.min(glass.h) / 2);
            let glass_bw = (ring + Fixed::from_int(2)).ceil();
            if hollow
                && shell_opa == 255
                && screen_radius <= Fixed::from_int(12)
                && glass_bw * Fixed::from_int(2) < glass.w.min(glass.h)
            {
                paint.draw(&DrawCommand::Border {
                    area: glass,
                    transform,
                    quad,
                    color: glass_col,
                    width: glass_bw,
                    radius: gr,
                    opa: shell_opa,
                });
            } else {
                paint.draw(&DrawCommand::Fill {
                    area: glass,
                    transform,
                    quad,
                    color: glass_col,
                    radius: gr,
                    opa: shell_opa,
                });
            }
            let rim = Rect::new(
                glass.x - Fixed::ONE,
                glass.y - Fixed::ONE,
                glass.w + Fixed::from_int(2),
                glass.h + Fixed::from_int(2),
            );
            paint.draw(&DrawCommand::Border {
                area: rim,
                transform,
                quad,
                color: hi,
                width: Fixed::ONE,
                radius: (gr + Fixed::ONE).min(rim.w.min(rim.h) / 2),
                opa: opa(46),
            });
        }
    }
}

/// Draw the clean Studio artboard card border (`Free` / `Custom`) plus subtle
/// corner registration ticks when in arbitrary locked `Custom` mode.
fn draw_free_or_custom_card(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    theme: &Theme,
    free_alpha: f32,
    ticks_alpha: f32,
    hollow: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let is_dark = theme.resolve(CANVAS).r < 128;
    let shadow = theme.resolve(SHADOW);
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
    draw_rect_shadow(
        paint,
        frame,
        Fixed::from_int(2),
        shadow,
        free_alpha * 0.65,
        is_dark,
        hollow,
    );
    if frame.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Border {
            area: frame,
            transform,
            quad,
            color: outline,
            width: Fixed::ONE,
            radius: Fixed::from_int(2),
            opa: opa(255, free_alpha),
        });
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
                if area.intersect(&clip).is_some() {
                    paint.draw(&DrawCommand::Fill {
                        area,
                        transform,
                        quad,
                        color: tick_color,
                        radius: Fixed::ZERO,
                        opa: tick_opa,
                    });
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
    let pad_l = Fixed::from_int(BEZEL_PAD_L);
    let pad_t = Fixed::from_int(BEZEL_PAD_T);
    let pad_r = Fixed::from_int(BEZEL_PAD_R);
    let pad_b = Fixed::from_int(BEZEL_PAD_B);
    let dst = snap_stage_rect(Rect::new(
        raw.x + pad_l,
        raw.y + pad_t,
        (raw.w - pad_l - pad_r).max(Fixed::ONE),
        (raw.h - pad_t - pad_b).max(Fixed::ONE),
    ));
    let clip = paint.clip();

    let (has_frame, target_w, target_h) = {
        let st = shared.borrow();
        (
            st.frame.is_some(),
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
        )
    };
    let inner_occ = if has_frame {
        opaque_inner_rect(dst, comp.screen_radius)
    } else {
        None
    };
    if let Some(occ) = inner_occ
        && clip_inside_rect(clip, occ)
    {
        return;
    }

    let shell_alpha = comp.shell_alpha.to_f32().clamp(0.0, 1.0) * bezel_alpha;
    let free_alpha = comp.free_alpha.to_f32().clamp(0.0, 1.0) * bezel_alpha;
    let ticks_alpha = comp.custom_ticks_alpha.to_f32().clamp(0.0, 1.0) * bezel_alpha;
    let hollow = has_frame && comp.screen_radius <= Fixed::from_int(12) && bezel_alpha >= 0.99;

    // Layer 1: Unified morphing chassis / Studio card border.
    if free_alpha > 0.01 {
        draw_free_or_custom_card(
            paint,
            dst,
            &theme,
            free_alpha,
            ticks_alpha,
            hollow && free_alpha >= 0.99,
        );
    }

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
    if shell_alpha > 0.01 {
        draw_unified_chassis(
            paint,
            shell,
            dst,
            comp.shell_radius,
            comp.screen_radius,
            comp.ring_w,
            comp.pcb_t.to_f32().clamp(0.0, 1.0),
            comp.lip_alpha.to_f32().clamp(0.0, 1.0),
            &theme,
            shell_alpha,
            hollow && shell_alpha >= 0.99,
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
        let opa = (vis_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        if opa == 0 {
            continue;
        }
        with_device_art(kind, target_w, target_h, dpr, pal, is_incoming, |art| {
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
            let (pos_x, pos_y, draw_w, draw_h) = if exact_fit {
                (
                    dst.x.to_f32() - art.pad_l,
                    dst.y.to_f32() - art.pad_t,
                    art.logical_w,
                    art.logical_h,
                )
            } else {
                // Anchor the hardware artwork's shell bounds directly to the
                // live morphing `shell` so fittings never protrude outside the
                // chassis edge while emerging or dissolving mid-morph.
                let sx = shell.w.to_f32() / art_shell_w;
                let sy = shell.h.to_f32() / art_shell_h;
                (
                    shell.x.to_f32() - (art.pad_l - art_il) * sx,
                    shell.y.to_f32() - (art.pad_t - art_it) * sy,
                    art.logical_w * sx,
                    art.logical_h * sy,
                )
            };
            let art_rect = Rect::new(
                Fixed::from_f32(pos_x.round()),
                Fixed::from_f32(pos_y.round()),
                Fixed::from_f32(draw_w.round().max(1.0)),
                Fixed::from_f32(draw_h.round().max(1.0)),
            );
            // Clamp blit clip strictly within StageBezelView's own `raw` bounds
            // so even dramatic mid-morph scale shifts guarantee zero ghosting.
            let Some(bounded) = art_rect.intersect(&raw).and_then(|r| r.intersect(&clip)) else {
                return;
            };
            let (strips, strip_len) = match inner_occ {
                Some(occ) => subtract_rect(bounded, occ),
                None => ([bounded, Rect::ZERO, Rect::ZERO, Rect::ZERO], 1),
            };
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
                opa,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            };
            for &strip in &strips[..strip_len] {
                paint.draw_clipped(&cmd, strip);
            }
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
            opa: 255,
            radius: comp.screen_radius,
            composite: CompositeMode::SourceOver,
        });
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
