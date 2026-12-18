//! Studio stage canvas split into three dirty-isolated views:
//!
//! - [`StageDotGridView`]: static full-stage dot-grid backdrop bound only to
//!   `bezel_alpha` (never `vis_x/y/w/h` or `frame_rev`), so switching presets
//!   never dirties the surrounding stage margin and steady-state Guest ticks
//!   short-circuit immediately when `paint.clip()` lies inside `guest_rect`.
//! - [`StageBezelView`]: tightly bounded `Position::Absolute` device frame
//!   (`vis ± STAGE_FRAME_MARGIN`) rendering the 3-layer diffused elevation
//!   shadow, dual-rim specular bezel, and corner registration ticks using
//!   O(perimeter) `DrawCommand::Border` rings with zero interior overdraw
//!   behind the opaque Guest viewport.
//! - [`GuestViewportView`]: exact Guest rect blit + optional pixel-boundary
//!   grid and eyedropper cell overlay, snapped to integer logical coordinates
//!   so spring transitions stay on the row-reusing aligned blit fast path.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::app::App;
use mirui::app::plugin::Plugin;
use mirui::ecs::World;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::factory::RendererFactory;
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::surface::Surface;
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::ComputedRect;
use mirui::ui::theme::Theme;
use mirui::ui::view::PaintCtx;

use super::state::SharedHostState;
use super::style::{BORDER, CANVAS, INFO, INK, MUTED, SHADOW};

/// Named widget ID attached to [`GuestViewportView`] so Host plugins can read
/// its laid-out [`ComputedRect`] in `post_render` without mutating state during
/// paint.
pub(crate) const GUEST_VIEWPORT_ID: &str = "studio_guest_viewport";

const DOT_STEP_PX: i32 = 20;
const DOT_TILE_CELLS: i32 = 8;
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

/// Synchronize [`SharedHostState::guest_rect`] from the laid-out
/// [`GuestViewportView`] (`ComputedRect`) after each render pass, keeping
/// [`guest_viewport_view`] pure and side-effect free.
pub(crate) fn sync_guest_rect(world: &World, state: &mut SharedHostState) {
    if let Some(entity) = world.find_by_id(GUEST_VIEWPORT_ID)
        && let Some(rect) = world.get::<ComputedRect>(entity)
    {
        state.guest_rect = snap_stage_rect(rect.0);
    }
}

/// Lightweight plugin for headless Studio snapshots that keeps
/// [`SharedHostState::guest_rect`] synced via `Plugin::post_render`.
///
/// **Inserts**
/// - hooks: `post_render`
pub(crate) struct GuestRectSyncPlugin(pub(crate) Rc<RefCell<SharedHostState>>);

impl<B: Surface, F: RendererFactory<B>> Plugin<B, F> for GuestRectSyncPlugin {
    fn build(&mut self, _app: &mut App<B, F>) {}

    fn post_render(&mut self, world: &mut World, _render_ns: Option<u64>) {
        sync_guest_rect(world, &mut self.0.borrow_mut());
    }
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

/// Extra margin around the Guest viewport needed by [`StageBezelView`] to
/// enclose the 3-layer drop shadow (`bottom +18 px`), dual-rim bezel (`±2 px`),
/// and corner registration ticks (`±13 px`).
pub(crate) const STAGE_FRAME_MARGIN: i32 = 18;

/// Snap an animated stage rect to integer logical coordinates so `StageBezelView`
/// and `GuestViewportView` remain pixel-flush with zero subpixel seams and hit
/// the aligned SW border/blit fast paths on every spring frame.
#[inline]
fn snap_stage_rect(rect: Rect) -> Rect {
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

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageDotGridView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Spring-animated dot-grid opacity (`0.0` Free ↔ `1.0` Locked).
    #[property]
    pub(crate) bezel_alpha: Fixed,
}

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageBezelView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Spring-animated bezel / shadow opacity (`0.0` Free ↔ `1.0` Locked).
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
}

#[mirui::view(component = StageDotGridView, name = "StageDotGridView", priority = 50)]
pub(crate) fn stage_dot_grid_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let bezel_alpha = comp.bezel_alpha.to_f32().clamp(0.0, 1.0);
    if bezel_alpha <= 0.02 {
        return;
    }
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let clip = paint.clip();

    // Steady-state Guest ticks only damage `GuestViewportView` (`guest_rect`).
    // Skip dot-grid work immediately when the dirty clip lies wholly inside
    // the opaque Guest frame.
    let (has_frame, guest_rect) = {
        let st = shared.borrow();
        (st.frame.is_some(), st.guest_rect)
    };
    if has_frame && clip_inside_rect(clip, guest_rect) {
        return;
    }

    let Some(vis) = rect.intersect(&clip) else {
        return;
    };
    let surface = theme.resolve(CANVAS);
    let outline = theme.resolve(BORDER);
    let dot_color = surface.blend_with(outline, Fixed::from_f32(0.75));
    let dot_opa = (bezel_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
    if dot_opa == 0 {
        return;
    }

    let ox = rect.x.to_int();
    let oy = rect.y.to_int();
    let vx0 = vis.x.floor().to_int();
    let vy0 = vis.y.floor().to_int();
    let vx1 = (vis.x + vis.w).ceil().to_int();
    let vy1 = (vis.y + vis.h).ceil().to_int();
    if vx1 <= vx0 || vy1 <= vy0 {
        return;
    }

    let transform = paint.transform();
    let quad = paint.quad();
    DOT_GRID_TILE.with(|cell| {
        let mut guard = cell.borrow_mut();
        let needs_build = !matches!(
            guard.as_ref(),
            Some(t) if t.surface == surface && t.dot == dot_color
        );
        if needs_build {
            *guard = DotGridTile::new(surface, dot_color);
        }
        if let Some(tile) = guard.as_ref() {
            let tx0 = (vx0 - ox).div_euclid(DOT_TILE_PX);
            let ty0 = (vy0 - oy).div_euclid(DOT_TILE_PX);
            let tx1 = (vx1 - ox - 1).div_euclid(DOT_TILE_PX);
            let ty1 = (vy1 - oy - 1).div_euclid(DOT_TILE_PX);
            let tile_size = Point {
                x: Fixed::from_int(DOT_TILE_PX),
                y: Fixed::from_int(DOT_TILE_PX),
            };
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
            return;
        }
        // Fallback if aligned tile allocation failed.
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
    });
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
    let margin = Fixed::from_int(STAGE_FRAME_MARGIN);
    let raw = paint.rect();
    let dst = snap_stage_rect(Rect::new(
        raw.x + margin,
        raw.y + margin,
        (raw.w - margin * Fixed::from_int(2)).max(Fixed::ONE),
        (raw.h - margin * Fixed::from_int(2)).max(Fixed::ONE),
    ));
    let clip = paint.clip();

    let has_frame = shared.borrow().frame.is_some();
    if has_frame && clip_inside_rect(clip, dst) {
        return;
    }

    let surface = theme.resolve(CANVAS);
    let outline = theme.resolve(BORDER);
    let ink = theme.resolve(INK);
    let muted = theme.resolve(MUTED);
    let shadow = theme.resolve(SHADOW);
    let scale_opa =
        |base: u8| -> u8 { (f32::from(base) * bezel_alpha).round().clamp(0.0, 255.0) as u8 };

    let transform = paint.transform();
    let quad = paint.quad();

    // 3-layer diffused ambient studio elevation shadow drawn as O(perimeter)
    // rounded border rings whose inner cutouts sit safely behind the opaque
    // Guest viewport, avoiding full-area interior overdraw on every frame.
    let shadow_outer = Rect::new(
        dst.x - Fixed::from_int(10),
        dst.y - Fixed::from_int(2),
        dst.w + Fixed::from_int(20),
        dst.h + Fixed::from_int(20),
    );
    if shadow_outer.intersect(&clip).is_some() {
        for (ox, oy, ew, eh, bw, rad, opa) in [
            (10, 6, 20, 20, 19, 12, 56u8),
            (6, 3, 12, 12, 14, 8, 96u8),
            (3, 1, 6, 6, 10, 5, 148u8),
        ] {
            let area = Rect::new(
                dst.x - Fixed::from_int(ox),
                dst.y - Fixed::from_int(oy - 4),
                dst.w + Fixed::from_int(ew),
                dst.h + Fixed::from_int(eh),
            );
            if area.intersect(&clip).is_some() {
                if has_frame {
                    paint.draw(&DrawCommand::Border {
                        area,
                        transform,
                        quad,
                        color: shadow,
                        width: Fixed::from_int(bw),
                        radius: Fixed::from_int(rad),
                        opa: scale_opa(opa),
                    });
                } else {
                    paint.draw(&DrawCommand::Fill {
                        area,
                        transform,
                        quad,
                        color: shadow,
                        radius: Fixed::from_int(rad),
                        opa: scale_opa(opa),
                    });
                }
            }
        }
    }

    // Precision dual-rim bezel + subtle specular top catch-light, also using
    // O(perimeter) borders so no pixels are overdrawn behind the Guest frame.
    let bezel_outer = Rect::new(
        dst.x - Fixed::from_int(2),
        dst.y - Fixed::from_int(2),
        dst.w + Fixed::from_int(4),
        dst.h + Fixed::from_int(4),
    );
    if bezel_outer.intersect(&clip).is_some() {
        let bezel_base = surface.blend_with(shadow, Fixed::from_f32(0.50));
        let bezel_rim = outline.blend_with(ink, Fixed::from_f32(0.08));
        let bezel_catch = outline.blend_with(ink, Fixed::from_f32(0.28));
        paint.draw(&DrawCommand::Border {
            area: bezel_outer,
            transform,
            quad,
            color: bezel_base,
            width: Fixed::from_int(2),
            radius: Fixed::from_int(3),
            opa: scale_opa(255),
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
            color: bezel_rim,
            width: Fixed::ONE,
            radius: Fixed::from_int(2),
            opa: scale_opa(255),
        });
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(dst.x, dst.y - Fixed::ONE, dst.w, Fixed::ONE),
            transform,
            quad,
            color: bezel_catch,
            radius: Fixed::ZERO,
            opa: scale_opa(180),
        });
    }

    // Subtle artboard corner registration ticks outside the 4 bezel corners.
    let tick_len = Fixed::from_int(7);
    let gap = Fixed::from_int(6);
    let ticks_bounds = Rect::new(
        dst.x - gap - tick_len,
        dst.y - gap - tick_len,
        dst.w + (gap + tick_len) * Fixed::from_int(2),
        dst.h + (gap + tick_len) * Fixed::from_int(2),
    );
    if ticks_bounds.intersect(&clip).is_some() {
        let tick_color = outline.blend_with(muted, Fixed::from_f32(0.45));
        let (x_l, x_r, y_t, y_b) = (dst.x, dst.x + dst.w, dst.y, dst.y + dst.h);
        let tick_opa = scale_opa(92);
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
            radius: Fixed::ZERO,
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
