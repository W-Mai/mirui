//! Studio stage canvas split into three dirty-isolated views matching Web
//! Playground's `.mv-stage-pane` + `MirvmDeviceFrame` aesthetic:
//!
//! - [`StageDotGridView`]: cached `160×160` opaque RGBA `10×10px` drafting
//!   dot-grid tile blitted via `memcpy` fast path, bound only to `grid_alpha`
//!   so spring transitions never dirty the surrounding stage margin and
//!   steady-state Guest ticks short-circuit in O(1) when `paint.clip()` lies
//!   wholly inside `guest_rect`.
//! - [`StageBezelView`]: tightly bounded `Position::Absolute` device enclosure
//!   rendering hardware-agnostic form factors (`Free`, `Compact`, `Watch`,
//!   `Handheld`, `Bar`, `Custom`) with O(perimeter) shadows and zero interior
//!   overdraw behind the opaque Guest viewport.
//! - [`GuestViewportView`]: pure read-only Guest framebuffer blit (hitting
//!   `blit_1to1_fast`/`blit_2to2_fast` `memcpy` for rectangular frames and
//!   antialiased circular clipping for `Watch`), plus clipped pixel grid and
//!   eyedropper highlight.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::theme::Theme;
use mirui::ui::view::PaintCtx;

use super::state::SharedHostState;
use super::style::{
    BORDER, CANVAS, CASE_EDGE, CASE_HIGHLIGHT, CASE_HOUSING, CASE_LIP, CASE_TRIM, INFO, INK, MUTED,
    OK, PRIMARY, RULE, SHADOW, STAGE_DOT, WARN, WELL,
};

/// Fixed padding enclosing every [`StageFrameKind`] enclosure and ambient
/// shadow (even at maximum scale clamp `s = 1.35` and across mid-flight spring
/// switches between arbitrary form factors), guaranteeing [`StageBezelView`]
/// never paints outside its own `PaintedCoverage` bounds.
pub(crate) const BEZEL_PAD_L: i32 = 86;
pub(crate) const BEZEL_PAD_T: i32 = 64;
pub(crate) const BEZEL_PAD_R: i32 = 86;
pub(crate) const BEZEL_PAD_B: i32 = 64;

/// Hardware-agnostic abstract viewport form factor selectable from the
/// floating stage dock (no vendor/chip branding).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StageFrameKind {
    #[default]
    Free,
    /// Compact horizontal display (`160×80`).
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

    /// Shell thickness `(left, top, right, bottom)` around the logical screen
    /// opening at visual size `(vis_w, vis_h)`, excluding drop-shadow bleed.
    pub(crate) fn shell_insets(self, vis_w: f32, vis_h: f32) -> (f32, f32, f32, f32) {
        match self {
            Self::Free => (1.0, 1.0, 1.0, 1.0),
            Self::Compact => (14.0, 10.0, 14.0, 10.0),
            Self::Watch => {
                let s = (vis_w.min(vis_h) / 240.0).clamp(0.55, 1.35);
                let rim = (19.0 * s).round();
                let band = (28.0 * s).round();
                let crown = (10.0 * s).round();
                (rim, rim + band, rim + crown, rim + band)
            }
            Self::Handheld => {
                let s = (vis_h / 240.0).clamp(0.55, 1.25);
                let side = (56.0 * s).round();
                let vert = (15.0 * s).round();
                (side, vert + 5.0, side, vert)
            }
            Self::Bar => {
                let s = (vis_h / 160.0).clamp(0.6, 1.25);
                let side = (28.0 * s).round();
                let vert = (13.0 * s).round();
                (side, vert + 4.0, side, vert)
            }
            Self::Custom => (14.0, 14.0, 14.0, 14.0),
        }
    }

    /// Screen blit corner radius (`vis_w / 2` for `Watch`, `0` for rectangular
    /// modes so large canvases stay on the `memcpy` blit fast path).
    pub(crate) fn screen_radius(self, vis_w: f32, vis_h: f32) -> Fixed {
        match self {
            Self::Watch => Fixed::from_f32((vis_w.min(vis_h) * 0.5).floor()),
            _ => Fixed::ZERO,
        }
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
/// the aligned SW border/blit fast paths on every spring frame.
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

#[inline]
fn mix(a: Color, b: Color, t: f32) -> Color {
    a.blend_with(b, Fixed::from_f32(t))
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageDotGridView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Spring-animated dot-grid opacity (`1.0` on UI stage, `0.0` in full-bleed Asset / HUD-hidden mode).
    #[property]
    pub(crate) bezel_alpha: Fixed,
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageBezelView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Active abstract form factor rendered around the Guest screen opening.
    #[property]
    pub(crate) frame_kind: StageFrameKind,
    /// Spring-animated shell opacity (`0.0` hidden / asset mode ↔ `1.0` active).
    #[property]
    pub(crate) bezel_alpha: Fixed,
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
    /// Optional rounded screen clip radius (non-zero for circular `Watch` dial).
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

    // Subtract the guaranteed-opaque rectangular `GuestViewportView` area from
    // `vis` without registering any ECS query dependency on `StageDotGridView`.
    let occluder = {
        let st = shared.borrow();
        if st.preview_matrix_open || st.frame.is_none() || st.frame_kind == StageFrameKind::Watch {
            None
        } else if st.session.is_asset_mode() {
            Some(rect)
        } else if st.guest_rect == st.stage_target_rect {
            Some(st.guest_rect)
        } else {
            // Mid-spring: only subtract the conservative interior overlap
            // (inset by 8px to tolerate spring overshoot) so newly exposed
            // margins repaint cleanly with zero ghosting.
            st.guest_rect
                .intersect(&st.stage_target_rect)
                .and_then(|overlap| {
                    let pad = Fixed::from_int(8);
                    let w = overlap.w - pad * Fixed::from_int(2);
                    let h = overlap.h - pad * Fixed::from_int(2);
                    (w > Fixed::ZERO && h > Fixed::ZERO)
                        .then(|| Rect::new(overlap.x + pad, overlap.y + pad, w, h))
                })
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
    let layers: [(i32, i32, i32, u8); 3] = if is_dark {
        [(10, 8, 20, 42), (6, 5, 13, 74), (3, 2, 7, 118)]
    } else {
        [(10, 8, 20, 14), (6, 5, 13, 24), (3, 2, 7, 38)]
    };
    for (spread, dy, bw, opa) in layers {
        let s = Fixed::from_int(spread);
        let area = Rect::new(
            shell.x - s,
            shell.y - s + Fixed::from_int(dy),
            shell.w + s * Fixed::from_int(2),
            shell.h + s * Fixed::from_int(2),
        );
        if area.intersect(&clip).is_some() {
            if hollow && Fixed::from_int(bw * 2) < area.w.min(area.h) {
                paint.draw(&DrawCommand::Border {
                    area,
                    transform,
                    quad,
                    color: shadow,
                    width: Fixed::from_int(bw),
                    radius: radius + s,
                    opa: scale_opa(opa),
                });
            } else {
                paint.draw(&DrawCommand::Fill {
                    area,
                    transform,
                    quad,
                    color: shadow,
                    radius: radius + s,
                    opa: scale_opa(opa),
                });
            }
        }
    }
}

fn draw_machined_shell(
    paint: &mut PaintCtx<'_>,
    shell: Rect,
    dst: Rect,
    radius: Fixed,
    theme: &Theme,
    alpha: f32,
    hollow: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let housing = theme.resolve(CASE_HOUSING);
    let lip = theme.resolve(CASE_LIP);
    let edge = theme.resolve(CASE_EDGE);
    let hi = theme.resolve(CASE_HIGHLIGHT);
    let shadow = theme.resolve(SHADOW);
    let is_dark = theme.resolve(CANVAS).r < 128;
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
    let shell_opa = opa(255);

    draw_rect_shadow(paint, shell, radius, shadow, alpha, is_dark, hollow);

    // Subtle 3px lower thickness lip (`0 5px 0 -1px var(--frame-lip)`).
    let lip_rect = Rect::new(
        shell.x + Fixed::ONE,
        shell.y + Fixed::from_int(3),
        (shell.w - Fixed::from_int(2)).max(Fixed::ONE),
        shell.h,
    );
    if lip_rect.intersect(&clip).is_some() {
        if hollow && shell_opa == 255 {
            // Opaque shell covers the interior; draw only a perimeter band so
            // the 3px lower lip and bottom rounded corners skip interior fill.
            let lip_bw = radius.ceil().max(Fixed::from_int(8));
            if lip_bw * Fixed::from_int(2) < lip_rect.w.min(lip_rect.h) {
                paint.draw(&DrawCommand::Border {
                    area: lip_rect,
                    transform,
                    quad,
                    color: lip,
                    width: lip_bw,
                    radius,
                    opa: 255,
                });
            } else {
                paint.draw(&DrawCommand::Fill {
                    area: lip_rect,
                    transform,
                    quad,
                    color: lip,
                    radius,
                    opa: 255,
                });
            }
        } else {
            paint.draw(&DrawCommand::Fill {
                area: lip_rect,
                transform,
                quad,
                color: lip,
                radius,
                opa: shell_opa,
            });
        }
    }

    // Main housing body + outer crisp edge + top specular highlight rim.
    if shell.intersect(&clip).is_some() {
        let inset_l = (dst.x - shell.x).max(Fixed::ZERO);
        let inset_r = ((shell.x + shell.w) - (dst.x + dst.w)).max(Fixed::ZERO);
        let inset_t = (dst.y - shell.y).max(Fixed::ZERO);
        let inset_b = ((shell.y + shell.h) - (dst.y + dst.h)).max(Fixed::ZERO);
        let ring_w = inset_l.max(inset_r).max(inset_t).max(inset_b).ceil();
        if hollow && ring_w > Fixed::ZERO && ring_w * Fixed::from_int(2) < shell.w.min(shell.h) {
            paint.draw(&DrawCommand::Border {
                area: shell,
                transform,
                quad,
                color: housing,
                width: ring_w,
                radius,
                opa: shell_opa,
            });
        } else {
            paint.draw(&DrawCommand::Fill {
                area: shell,
                transform,
                quad,
                color: housing,
                radius,
                opa: shell_opa,
            });
        }
        paint.draw(&DrawCommand::Border {
            area: shell,
            transform,
            quad,
            color: edge,
            width: Fixed::ONE,
            radius,
            opa: opa(235),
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
            radius: (radius - Fixed::ONE).max(Fixed::ZERO),
            opa: opa(if is_dark { 52 } else { 150 }),
        });
    }
}

fn draw_screen_opening(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    ring_px: i32,
    corner: Fixed,
    theme: &Theme,
    alpha: f32,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
    let r = Fixed::from_int(ring_px);
    let glass = Rect::new(
        dst.x - r,
        dst.y - r,
        dst.w + r * Fixed::from_int(2),
        dst.h + r * Fixed::from_int(2),
    );
    if glass.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Border {
            area: glass,
            transform,
            quad,
            color: Color::rgb(6, 8, 11),
            width: r,
            radius: corner + r,
            opa: opa(255),
        });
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
            color: theme.resolve(CASE_HIGHLIGHT),
            width: Fixed::ONE,
            radius: corner + r + Fixed::ONE,
            opa: opa(48),
        });
    }
}

fn draw_free_card_frame(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    theme: &Theme,
    alpha: f32,
    has_frame: bool,
) {
    let is_dark = theme.resolve(CANVAS).r < 128;
    let shadow = theme.resolve(SHADOW);
    let outline = theme.resolve(BORDER);
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };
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
        alpha * 0.7,
        is_dark,
        has_frame,
    );
    if frame.intersect(&paint.clip()).is_some() {
        paint.draw(&DrawCommand::Border {
            area: frame,
            transform: paint.transform(),
            quad: paint.quad(),
            color: outline,
            width: Fixed::ONE,
            radius: Fixed::from_int(2),
            opa: opa(255),
        });
    }
}

fn draw_watch_frame(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    theme: &Theme,
    alpha: f32,
    has_frame: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let housing = theme.resolve(CASE_HOUSING);
    let lip = theme.resolve(CASE_LIP);
    let edge = theme.resolve(CASE_EDGE);
    let hi = theme.resolve(CASE_HIGHLIGHT);
    let trim = theme.resolve(CASE_TRIM);
    let ink = theme.resolve(INK);
    let shadow = theme.resolve(SHADOW);
    let is_dark = theme.resolve(CANVAS).r < 128;
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };

    let d = dst.w.min(dst.h).to_f32();
    let s = (d / 240.0).clamp(0.55, 1.35);
    let rim = (18.0 * s).round();
    let cx = dst.x.to_f32() + dst.w.to_f32() * 0.5;
    let cy = dst.y.to_f32() + dst.h.to_f32() * 0.5;
    let outer_r = d * 0.5 + rim;

    // Tapered minimalist watch strap stubs (upper & lower, softly stepped).
    let band_w = (d * 0.48).round();
    let band_h = (28.0 * s).round();
    let strap_col = mix(housing, lip, 0.45);
    let bx = (cx - band_w * 0.5).round();
    for (by, fade) in [
        ((cy - outer_r - band_h + 10.0 * s).round(), 185u8),
        ((cy + outer_r - 10.0 * s).round(), 185u8),
    ] {
        let band = Rect::new(
            Fixed::from_f32(bx),
            Fixed::from_f32(by),
            Fixed::from_f32(band_w),
            Fixed::from_f32(band_h),
        );
        if band.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Fill {
                area: band,
                transform,
                quad,
                color: strap_col,
                radius: Fixed::from_f32(5.0 * s),
                opa: opa(fade),
            });
            paint.draw(&DrawCommand::Border {
                area: band,
                transform,
                quad,
                color: edge,
                width: Fixed::ONE,
                radius: Fixed::from_f32(5.0 * s),
                opa: opa(160),
            });
        }
    }

    // Side knurled crown + lower pusher on right rim.
    let crown_w = (10.0 * s).round().max(5.0);
    let crown_h = (34.0 * s).round().max(16.0);
    let crown = Rect::new(
        Fixed::from_f32((cx + outer_r - 3.0).round()),
        Fixed::from_f32((cy - crown_h * 0.5).round()),
        Fixed::from_f32(crown_w),
        Fixed::from_f32(crown_h),
    );
    if crown.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Fill {
            area: crown,
            transform,
            quad,
            color: mix(housing, hi, 0.25),
            radius: Fixed::from_f32(3.0),
            opa: opa(255),
        });
        paint.draw(&DrawCommand::Border {
            area: crown,
            transform,
            quad,
            color: edge,
            width: Fixed::ONE,
            radius: Fixed::from_f32(3.0),
            opa: opa(220),
        });
        // Subtle knurling lines across crown.
        let step = (4.0 * s).round().max(3.0);
        let mut ky = crown.y.to_f32() + 4.0;
        while ky < crown.y.to_f32() + crown_h - 3.0 {
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(
                    crown.x + Fixed::from_int(2),
                    Fixed::from_f32(ky),
                    (crown.w - Fixed::from_int(4)).max(Fixed::ONE),
                    Fixed::ONE,
                ),
                transform,
                quad,
                color: trim,
                radius: Fixed::ZERO,
                opa: opa(150),
            });
            ky += step;
        }
    }

    let pusher_h = (18.0 * s).round().max(10.0);
    let pusher = Rect::new(
        Fixed::from_f32((cx + outer_r - 7.0 * s).round()),
        Fixed::from_f32((cy + outer_r * 0.36).round()),
        Fixed::from_f32((8.0 * s).round().max(4.0)),
        Fixed::from_f32(pusher_h),
    );
    if pusher.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Fill {
            area: pusher,
            transform,
            quad,
            color: mix(housing, hi, 0.15),
            radius: Fixed::from_f32(3.0),
            opa: opa(255),
        });
        paint.draw(&DrawCommand::Border {
            area: pusher,
            transform,
            quad,
            color: edge,
            width: Fixed::ONE,
            radius: Fixed::from_f32(3.0),
            opa: opa(200),
        });
    }

    // Circular machined case + shadow + dark inner bezel ring.
    let shell = Rect::new(
        Fixed::from_f32((cx - outer_r).round()),
        Fixed::from_f32((cy - outer_r).round()),
        Fixed::from_f32((outer_r * 2.0).round()),
        Fixed::from_f32((outer_r * 2.0).round()),
    );
    let shell_rad = Fixed::from_f32(outer_r.round());
    let ring = (5.0 * s).round().max(3.0);
    let hollow_watch = has_frame && opa(255) == 255;
    draw_rect_shadow(
        paint,
        shell,
        shell_rad,
        shadow,
        alpha,
        is_dark,
        hollow_watch,
    );

    if shell.intersect(&clip).is_some() {
        let shell_ring_w = Fixed::from_f32((rim - ring + 3.0).ceil().max(4.0));
        if hollow_watch && shell_ring_w * Fixed::from_int(2) < shell.w.min(shell.h) {
            paint.draw(&DrawCommand::Border {
                area: shell,
                transform,
                quad,
                color: housing,
                width: shell_ring_w,
                radius: shell_rad,
                opa: opa(255),
            });
        } else {
            paint.draw(&DrawCommand::Fill {
                area: shell,
                transform,
                quad,
                color: housing,
                radius: shell_rad,
                opa: opa(255),
            });
        }
        paint.draw(&DrawCommand::Border {
            area: shell,
            transform,
            quad,
            color: edge,
            width: Fixed::ONE,
            radius: shell_rad,
            opa: opa(240),
        });
        let hi_ring = Rect::new(
            shell.x + Fixed::ONE,
            shell.y + Fixed::ONE,
            shell.w - Fixed::from_int(2),
            shell.h - Fixed::from_int(2),
        );
        paint.draw(&DrawCommand::Border {
            area: hi_ring,
            transform,
            quad,
            color: hi,
            width: Fixed::ONE,
            radius: (shell_rad - Fixed::ONE).max(Fixed::ZERO),
            opa: opa(if is_dark { 64 } else { 170 }),
        });

        // 12 precision dial hour index pips along the bezel ring.
        let tick_r = d * 0.5 + rim * 0.58;
        for i in 0..12 {
            let angle = (i as f32) * (core::f32::consts::TAU / 12.0);
            let tx = cx + tick_r * angle.cos();
            let ty = cy + tick_r * angle.sin();
            let sz = if i % 3 == 0 { 3.0 } else { 2.0 };
            let pip = Rect::new(
                Fixed::from_f32((tx - sz * 0.5).round()),
                Fixed::from_f32((ty - sz * 0.5).round()),
                Fixed::from_f32(sz),
                Fixed::from_f32(sz),
            );
            if pip.intersect(&clip).is_some() {
                paint.draw(&DrawCommand::Fill {
                    area: pip,
                    transform,
                    quad,
                    color: ink,
                    radius: Fixed::from_f32(sz * 0.5),
                    opa: opa(if i % 3 == 0 { 130 } else { 64 }),
                });
            }
        }
    }

    // Dark recessed circular glass surround right behind the circular Guest clip.
    let glass = Rect::new(
        Fixed::from_f32((cx - d * 0.5 - ring).round()),
        Fixed::from_f32((cy - d * 0.5 - ring).round()),
        Fixed::from_f32((d + ring * 2.0).round()),
        Fixed::from_f32((d + ring * 2.0).round()),
    );
    if glass.intersect(&clip).is_some() {
        let gr = Fixed::from_f32((d * 0.5 + ring).round());
        let glass_ring_w = Fixed::from_f32((ring + 3.0).ceil());
        if hollow_watch && glass_ring_w * Fixed::from_int(2) < glass.w.min(glass.h) {
            paint.draw(&DrawCommand::Border {
                area: glass,
                transform,
                quad,
                color: Color::rgb(6, 8, 11),
                width: glass_ring_w,
                radius: gr,
                opa: opa(255),
            });
        } else {
            paint.draw(&DrawCommand::Fill {
                area: glass,
                transform,
                quad,
                color: Color::rgb(6, 8, 11),
                radius: gr,
                opa: opa(255),
            });
        }
        paint.draw(&DrawCommand::Border {
            area: glass,
            transform,
            quad,
            color: hi,
            width: Fixed::ONE,
            radius: gr,
            opa: opa(55),
        });
    }
}

fn draw_handheld_frame(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    theme: &Theme,
    alpha: f32,
    has_frame: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let edge = theme.resolve(CASE_EDGE);
    let hi = theme.resolve(CASE_HIGHLIGHT);
    let trim = theme.resolve(CASE_TRIM);
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };

    let s = (dst.h.to_f32() / 240.0).clamp(0.55, 1.25);
    let side = (56.0 * s).round();
    let vert = (15.0 * s).round();
    let shell = Rect::new(
        Fixed::from_f32(dst.x.to_f32() - side),
        Fixed::from_f32(dst.y.to_f32() - vert),
        Fixed::from_f32(dst.w.to_f32() + side * 2.0),
        Fixed::from_f32(dst.h.to_f32() + vert * 2.0),
    );
    let shell_rad = Fixed::from_f32((32.0 * s).round());

    // Top L/R shoulder triggers.
    let sh_w = (38.0 * s).round();
    let sh_h = (5.0 * s).round().max(3.0);
    for sx in [
        shell.x.to_f32() + (26.0 * s).round(),
        shell.x.to_f32() + shell.w.to_f32() - (26.0 * s).round() - sh_w,
    ] {
        let sh = Rect::new(
            Fixed::from_f32(sx),
            Fixed::from_f32(shell.y.to_f32() - sh_h + 1.0),
            Fixed::from_f32(sh_w),
            Fixed::from_f32(sh_h),
        );
        if sh.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Fill {
                area: sh,
                transform,
                quad,
                color: trim,
                radius: Fixed::from_int(3),
                opa: opa(245),
            });
            paint.draw(&DrawCommand::Border {
                area: sh,
                transform,
                quad,
                color: edge,
                width: Fixed::ONE,
                radius: Fixed::from_int(3),
                opa: opa(210),
            });
        }
    }

    draw_machined_shell(paint, shell, dst, shell_rad, theme, alpha, has_frame);
    draw_screen_opening(
        paint,
        dst,
        (5.0 * s).round().max(3.0) as i32,
        Fixed::from_int(3),
        theme,
        alpha,
    );

    // Left D-pad silhouette.
    let left_cx = shell.x.to_f32() + side * 0.5;
    let ctrl_cy = dst.y.to_f32() + dst.h.to_f32() * 0.28;
    let arm_len = (34.0 * s).round().max(18.0);
    let arm_w = (12.0 * s).round().max(6.0);
    let dpad_v = Rect::new(
        Fixed::from_f32((left_cx - arm_w * 0.5).round()),
        Fixed::from_f32((ctrl_cy - arm_len * 0.5).round()),
        Fixed::from_f32(arm_w),
        Fixed::from_f32(arm_len),
    );
    let dpad_h = Rect::new(
        Fixed::from_f32((left_cx - arm_len * 0.5).round()),
        Fixed::from_f32((ctrl_cy - arm_w * 0.5).round()),
        Fixed::from_f32(arm_len),
        Fixed::from_f32(arm_w),
    );
    for bar in [dpad_v, dpad_h] {
        if bar.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Fill {
                area: bar,
                transform,
                quad,
                color: trim,
                radius: Fixed::from_int(2),
                opa: opa(235),
            });
        }
    }

    // Right 4 tactile diamond action buttons (muted semantic color dots).
    let right_cx = dst.x.to_f32() + dst.w.to_f32() + side * 0.5;
    let btn_d = (12.0 * s).round().max(7.0);
    let spread = (12.5 * s).round().max(7.0);
    let dot_colors = [
        theme.resolve(PRIMARY),
        theme.resolve(OK),
        theme.resolve(WARN),
        theme.resolve(INFO),
    ];
    for ((dx, dy), accent) in [(0.0, -spread), (-spread, 0.0), (spread, 0.0), (0.0, spread)]
        .into_iter()
        .zip(dot_colors)
    {
        let area = Rect::new(
            Fixed::from_f32((right_cx + dx - btn_d * 0.5).round()),
            Fixed::from_f32((ctrl_cy + dy - btn_d * 0.5).round()),
            Fixed::from_f32(btn_d),
            Fixed::from_f32(btn_d),
        );
        if area.intersect(&clip).is_some() {
            let rad = Fixed::from_f32(btn_d * 0.5);
            paint.draw(&DrawCommand::Fill {
                area,
                transform,
                quad,
                color: trim,
                radius: rad,
                opa: opa(245),
            });
            paint.draw(&DrawCommand::Border {
                area,
                transform,
                quad,
                color: mix(edge, accent, 0.35),
                width: Fixed::ONE,
                radius: rad,
                opa: opa(190),
            });
        }
    }

    // Lower dual analog thumbstick silhouettes.
    let stick_cy = dst.y.to_f32() + dst.h.to_f32() * 0.68;
    let stick_d = (28.0 * s).round().max(16.0);
    for sx in [left_cx, right_cx] {
        let outer = Rect::new(
            Fixed::from_f32((sx - stick_d * 0.5).round()),
            Fixed::from_f32((stick_cy - stick_d * 0.5).round()),
            Fixed::from_f32(stick_d),
            Fixed::from_f32(stick_d),
        );
        if outer.intersect(&clip).is_some() {
            let rad = Fixed::from_f32(stick_d * 0.5);
            paint.draw(&DrawCommand::Fill {
                area: outer,
                transform,
                quad,
                color: trim,
                radius: rad,
                opa: opa(235),
            });
            paint.draw(&DrawCommand::Border {
                area: outer,
                transform,
                quad,
                color: hi,
                width: Fixed::ONE,
                radius: rad,
                opa: opa(55),
            });
            let inner_d = (stick_d * 0.58).round();
            let inner = Rect::new(
                Fixed::from_f32((sx - inner_d * 0.5).round()),
                Fixed::from_f32((stick_cy - inner_d * 0.5).round()),
                Fixed::from_f32(inner_d),
                Fixed::from_f32(inner_d),
            );
            paint.draw(&DrawCommand::Border {
                area: inner,
                transform,
                quad,
                color: edge,
                width: Fixed::ONE,
                radius: Fixed::from_f32(inner_d * 0.5),
                opa: opa(160),
            });
        }
    }
}

fn draw_bar_frame(paint: &mut PaintCtx<'_>, dst: Rect, theme: &Theme, alpha: f32, has_frame: bool) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let edge = theme.resolve(CASE_EDGE);
    let trim = theme.resolve(CASE_TRIM);
    let info = theme.resolve(INFO);
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };

    let s = (dst.h.to_f32() / 160.0).clamp(0.6, 1.25);
    let side = (28.0 * s).round();
    let vert = (13.0 * s).round();
    let shell = Rect::new(
        Fixed::from_f32(dst.x.to_f32() - side),
        Fixed::from_f32(dst.y.to_f32() - vert),
        Fixed::from_f32(dst.w.to_f32() + side * 2.0),
        Fixed::from_f32(dst.h.to_f32() + vert * 2.0),
    );
    let shell_rad = Fixed::from_f32((20.0 * s).round());

    // Minimalist top rocker & power trim bars.
    let btn_h = (4.0 * s).round().max(3.0);
    for (offset_r, bw) in [(66.0 * s, 36.0 * s), (32.0 * s, 18.0 * s)] {
        let bx = shell.x.to_f32() + shell.w.to_f32() - offset_r - bw;
        let area = Rect::new(
            Fixed::from_f32(bx.round()),
            Fixed::from_f32(shell.y.to_f32() - btn_h + 1.0),
            Fixed::from_f32(bw.round()),
            Fixed::from_f32(btn_h),
        );
        if area.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Fill {
                area,
                transform,
                quad,
                color: trim,
                radius: Fixed::from_int(2),
                opa: opa(240),
            });
            paint.draw(&DrawCommand::Border {
                area,
                transform,
                quad,
                color: edge,
                width: Fixed::ONE,
                radius: Fixed::from_int(2),
                opa: opa(200),
            });
        }
    }

    draw_machined_shell(paint, shell, dst, shell_rad, theme, alpha, has_frame);
    draw_screen_opening(
        paint,
        dst,
        (4.0 * s).round().max(3.0) as i32,
        Fixed::from_int(4),
        theme,
        alpha,
    );

    // Side acoustic dot grilles (left & right).
    let grille_h = dst.h.to_f32() * 0.48;
    let gy0 = dst.y.to_f32() + (dst.h.to_f32() - grille_h) * 0.5;
    let step = (6.0 * s).round().max(4.0);
    let dot_s = (2.0 * s).round().max(2.0);
    for gx_base in [
        shell.x.to_f32() + side * 0.34,
        dst.x.to_f32() + dst.w.to_f32() + side * 0.44,
    ] {
        for col in 0..2 {
            let gx = (gx_base + col as f32 * step).round();
            let mut gy = gy0;
            while gy < gy0 + grille_h {
                let dot = Rect::new(
                    Fixed::from_f32(gx),
                    Fixed::from_f32(gy.round()),
                    Fixed::from_f32(dot_s),
                    Fixed::from_f32(dot_s),
                );
                if dot.intersect(&clip).is_some() {
                    paint.draw(&DrawCommand::Fill {
                        area: dot,
                        transform,
                        quad,
                        color: trim,
                        radius: Fixed::ONE,
                        opa: opa(190),
                    });
                }
                gy += step;
            }
        }
    }

    // Subtle bottom-right status LED bar.
    let led = Rect::new(
        Fixed::from_f32((dst.x.to_f32() + dst.w.to_f32() - 26.0 * s).round()),
        Fixed::from_f32((shell.y.to_f32() + shell.h.to_f32() - 6.0).round()),
        Fixed::from_f32((14.0 * s).round().max(8.0)),
        Fixed::from_int(2),
    );
    if led.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Fill {
            area: led,
            transform,
            quad,
            color: info,
            radius: Fixed::ONE,
            opa: opa(200),
        });
    }
}

fn draw_compact_or_custom_frame(
    paint: &mut PaintCtx<'_>,
    dst: Rect,
    kind: StageFrameKind,
    theme: &Theme,
    alpha: f32,
    has_frame: bool,
) {
    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let outline = theme.resolve(BORDER);
    let muted = theme.resolve(MUTED);
    let opa = |base: u8| -> u8 { (f32::from(base) * alpha).round().clamp(0.0, 255.0) as u8 };

    if kind == StageFrameKind::Compact {
        let shell = Rect::new(
            dst.x - Fixed::from_int(14),
            dst.y - Fixed::from_int(10),
            dst.w + Fixed::from_int(28),
            dst.h + Fixed::from_int(20),
        );
        draw_machined_shell(
            paint,
            shell,
            dst,
            Fixed::from_int(10),
            theme,
            alpha,
            has_frame,
        );
        draw_screen_opening(paint, dst, 3, Fixed::from_int(2), theme, alpha);
        return;
    }

    // Refined neutral Studio bezel for arbitrary locked dimensions.
    let is_dark = theme.resolve(CANVAS).r < 128;
    let bezel_outer = Rect::new(
        dst.x - Fixed::from_int(2),
        dst.y - Fixed::from_int(2),
        dst.w + Fixed::from_int(4),
        dst.h + Fixed::from_int(4),
    );
    draw_rect_shadow(
        paint,
        bezel_outer,
        Fixed::from_int(3),
        theme.resolve(SHADOW),
        alpha,
        is_dark,
        has_frame,
    );
    if bezel_outer.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Border {
            area: bezel_outer,
            transform,
            quad,
            color: theme.resolve(CASE_EDGE),
            width: Fixed::from_int(2),
            radius: Fixed::from_int(3),
            opa: opa(220),
        });
        paint.draw(&DrawCommand::Border {
            area: Rect::new(
                dst.x - Fixed::ONE,
                dst.y - Fixed::ONE,
                dst.w + Fixed::from_int(2),
                dst.h + Fixed::from_int(2),
            ),
            transform,
            quad,
            color: outline,
            width: Fixed::ONE,
            radius: Fixed::from_int(2),
            opa: opa(255),
        });
    }

    // Minimalist corner registration ticks outside the bezel corners.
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
        let tick_opa = opa(96);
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

    let has_frame = shared.borrow().frame.is_some();
    if has_frame && comp.frame_kind != StageFrameKind::Watch && clip_inside_rect(clip, dst) {
        return;
    }

    match comp.frame_kind {
        StageFrameKind::Free => draw_free_card_frame(paint, dst, &theme, bezel_alpha, has_frame),
        StageFrameKind::Watch => draw_watch_frame(paint, dst, &theme, bezel_alpha, has_frame),
        StageFrameKind::Handheld => draw_handheld_frame(paint, dst, &theme, bezel_alpha, has_frame),
        StageFrameKind::Bar => draw_bar_frame(paint, dst, &theme, bezel_alpha, has_frame),
        StageFrameKind::Compact | StageFrameKind::Custom => draw_compact_or_custom_frame(
            paint,
            dst,
            comp.frame_kind,
            &theme,
            bezel_alpha,
            has_frame,
        ),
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

    let state = shared.borrow();
    let Some(tile) = state.matrix_tiles.iter().find(|t| t.index == comp.index) else {
        return;
    };
    let pad = 8.0_f32;
    let avail_w = (rect.w.to_f32() - pad * 2.0).max(16.0);
    let avail_h = (rect.h.to_f32() - pad * 2.0).max(16.0);
    let tw = f32::from(tile.width.max(1));
    let th = f32::from(tile.height.max(1));
    let scale = (avail_w / tw).min(avail_h / th).min(2.0);
    let dst_w = (tw * scale).round().max(1.0);
    let dst_h = (th * scale).round().max(1.0);
    let dst_x = rect.x.to_f32() + ((rect.w.to_f32() - dst_w) * 0.5).floor();
    let dst_y = rect.y.to_f32() + ((rect.h.to_f32() - dst_h) * 0.5).floor();
    let dst = Rect::new(
        Fixed::from_f32(dst_x),
        Fixed::from_f32(dst_y),
        Fixed::from_f32(dst_w),
        Fixed::from_f32(dst_h),
    );
    paint.draw(&DrawCommand::Blit {
        pos: Point { x: dst.x, y: dst.y },
        size: Point { x: dst.w, y: dst.h },
        transform,
        quad,
        texture: &tile.texture,
        opa: 255,
        radius: Fixed::from_int(5),
        composite: CompositeMode::SourceOver,
    });
    paint.draw(&DrawCommand::Border {
        area: Rect::new(
            dst.x - Fixed::ONE,
            dst.y - Fixed::ONE,
            dst.w + Fixed::from_int(2),
            dst.h + Fixed::from_int(2),
        ),
        transform,
        quad,
        color: theme.resolve(BORDER),
        width: Fixed::ONE,
        radius: Fixed::from_int(6),
        opa: 235,
    });
}
