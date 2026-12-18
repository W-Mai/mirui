//! Declarative, aspect-ratio-preserving, pixel-art-aware asset inspection
//! canvas built on `#[mirui::model]` + `Position::Absolute` child composition.
//!
//! Damage isolation (`O(damage)` pan, zoom, hover cell, 1:1 corner loupe, and
//! `FRAMES` timeline updates) is handled natively by `mirui`'s `PaintedCoverage`
//! rather than hand-rolled dirty-rect tracking.

use std::cell::RefCell;
use std::time::Instant;

use mirui::app::App;
use mirui::app::plugin::Plugin;
use mirui::core::cache::Handle;
use mirui::ecs::World;
use mirui::input::event::input::InputEvent;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::factory::RendererFactory;
use mirui::render::texture::{AlignedBytes, ColorFormat, SharedTexturePixels, Texture};
use mirui::surface::{DisplayInfo, Surface};
use mirui::types::{Color, Fixed, Point, Rect};
use mirui::ui::theme::Theme;

use super::{AssetBackdrop, AssetCanvasControl, AssetCanvasState, AssetPixelSample, AssetZoom};
use crate::preview::hud::style::{
    BACKDROP_DARK, BACKDROP_LIGHT, BORDER, CHECKER_A, CHECKER_B, INK, SHADOW,
};

const CHECKER_CELL_PX: i32 = 14;
const CHECKER_TILE_CELLS: i32 = 16; // Even cell count guarantees seamless tiling.
const CHECKER_TILE_PX: i32 = CHECKER_CELL_PX * CHECKER_TILE_CELLS;

/// Height of the optional headless `--snapshot` embedded metadata header
/// (`30px` bar + `1px` hairline divider).
pub(super) const EMBEDDED_HEADER_HEIGHT: i32 = 31;

/// Halo padding around the sprite `dst` inside `AssetSpriteView` so its shadow
/// (`[-3, +1, +6, +5]`) and 1px hairline border (`[-1, -1, +2, +2]`) stay
/// strictly inside `AssetSpriteView`'s `ComputedRect` / `PaintedCoverage`.
pub(super) const SPRITE_HALO_LEFT: i32 = 4;
pub(super) const SPRITE_HALO_TOP: i32 = 2;
pub(super) const SPRITE_HALO_RIGHT: i32 = 4;
pub(super) const SPRITE_HALO_BOTTOM: i32 = 7;

/// Halo padding around `VECTOR` bounds inside `VectorContentView` so stroke
/// caps/joins stay strictly inside its `PaintedCoverage`.
pub(super) const VECTOR_HALO_PAD: i32 = 16;

struct CheckerTile {
    light: Color,
    dark: Color,
    texture: Texture<'static>,
}

impl CheckerTile {
    fn new(light: Color, dark: Color) -> Option<Self> {
        let side = CHECKER_TILE_PX as usize;
        let mut bytes = AlignedBytes::zeroed(side * side * 4, 16)?;
        let light_px = [light.r, light.g, light.b, 255];
        let dark_px = [dark.r, dark.g, dark.b, 255];
        let cell = CHECKER_CELL_PX as usize;
        let slice = bytes.as_mut_slice();
        for y in 0..side {
            let cy = y / cell;
            let row = &mut slice[y * side * 4..(y + 1) * side * 4];
            for (x, px) in row.chunks_exact_mut(4).enumerate() {
                let cx = x / cell;
                px.copy_from_slice(if (cx + cy) & 1 == 0 {
                    &light_px
                } else {
                    &dark_px
                });
            }
        }
        let shared = SharedTexturePixels::new(bytes);
        let texture = Texture::from_shared_pixels(
            shared,
            CHECKER_TILE_PX as u16,
            CHECKER_TILE_PX as u16,
            ColorFormat::RGBA8888,
        )
        .ok()?;
        Some(Self {
            light,
            dark,
            texture,
        })
    }
}

thread_local! {
    static CHECKER_TILE: RefCell<Option<CheckerTile>> = const { RefCell::new(None) };
}

/// Snapshot of derived visual fields synced into [`AssetCanvasModel`].
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct AssetCanvasSnapshot {
    pub backdrop: AssetBackdrop,
    pub pixel_grid: bool,
    pub effective_scale: Fixed,
    pub sprite_x: Fixed,
    pub sprite_y: Fixed,
    pub sprite_w: Fixed,
    pub sprite_h: Fixed,
    pub hover_visible: bool,
    pub hover_x: Fixed,
    pub hover_y: Fixed,
    pub hover_w: Fixed,
    pub hover_h: Fixed,
    pub loupe_visible: bool,
    pub loupe_x: Fixed,
    pub loupe_y: Fixed,
    pub rail_y: Fixed,
    pub timeline_pct: Fixed,
    pub frame_rev: u64,
}

impl Default for AssetCanvasSnapshot {
    fn default() -> Self {
        Self {
            backdrop: AssetBackdrop::Checker,
            pixel_grid: false,
            effective_scale: Fixed::ONE,
            sprite_x: Fixed::ZERO,
            sprite_y: Fixed::ZERO,
            sprite_w: Fixed::ZERO,
            sprite_h: Fixed::ZERO,
            hover_visible: false,
            hover_x: Fixed::ZERO,
            hover_y: Fixed::ZERO,
            hover_w: Fixed::ZERO,
            hover_h: Fixed::ZERO,
            loupe_visible: false,
            loupe_x: Fixed::ZERO,
            loupe_y: Fixed::ZERO,
            rail_y: Fixed::ZERO,
            timeline_pct: Fixed::ZERO,
            frame_rev: 0,
        }
    }
}

/// Reactive Guest model driving the layered `IMAGE` / `FRAMES` / `VECTOR`
/// asset stage. Per-field diffing ensures pan/zoom never dirties the backdrop,
/// hover never dirties the sprite, and `FRAMES` ticks dirty only the sprite,
/// 1:1 loupe, and 3px timeline rail.
#[mirui::model]
#[derive(Default)]
pub(crate) struct AssetCanvasModel {
    #[observe]
    pub backdrop: AssetBackdrop,
    #[observe]
    pub pixel_grid: bool,
    #[observe]
    pub effective_scale: Fixed,
    #[observe]
    pub sprite_x: Fixed,
    #[observe]
    pub sprite_y: Fixed,
    #[observe]
    pub sprite_w: Fixed,
    #[observe]
    pub sprite_h: Fixed,
    #[observe]
    pub hover_visible: bool,
    #[observe]
    pub hover_x: Fixed,
    #[observe]
    pub hover_y: Fixed,
    #[observe]
    pub hover_w: Fixed,
    #[observe]
    pub hover_h: Fixed,
    #[observe]
    pub loupe_visible: bool,
    #[observe]
    pub loupe_x: Fixed,
    #[observe]
    pub loupe_y: Fixed,
    #[observe]
    pub rail_y: Fixed,
    #[observe]
    pub timeline_pct: Fixed,
    #[observe]
    pub frame_rev: u64,
}

#[mirui::model]
impl AssetCanvasModel {
    pub fn from_snapshot(snap: AssetCanvasSnapshot) -> Self {
        Self {
            backdrop: snap.backdrop,
            pixel_grid: snap.pixel_grid,
            effective_scale: snap.effective_scale,
            sprite_x: snap.sprite_x,
            sprite_y: snap.sprite_y,
            sprite_w: snap.sprite_w,
            sprite_h: snap.sprite_h,
            hover_visible: snap.hover_visible,
            hover_x: snap.hover_x,
            hover_y: snap.hover_y,
            hover_w: snap.hover_w,
            hover_h: snap.hover_h,
            loupe_visible: snap.loupe_visible,
            loupe_x: snap.loupe_x,
            loupe_y: snap.loupe_y,
            rail_y: snap.rail_y,
            timeline_pct: snap.timeline_pct,
            frame_rev: snap.frame_rev,
        }
    }

    pub fn apply_snapshot(&mut self, snap: AssetCanvasSnapshot) {
        macro_rules! set_if_changed {
            ($field:ident) => {
                if self.$field != snap.$field {
                    self.$field = snap.$field;
                }
            };
        }
        set_if_changed!(backdrop);
        set_if_changed!(pixel_grid);
        set_if_changed!(effective_scale);
        set_if_changed!(sprite_x);
        set_if_changed!(sprite_y);
        set_if_changed!(sprite_w);
        set_if_changed!(sprite_h);
        set_if_changed!(hover_visible);
        set_if_changed!(hover_x);
        set_if_changed!(hover_y);
        set_if_changed!(hover_w);
        set_if_changed!(hover_h);
        set_if_changed!(loupe_visible);
        set_if_changed!(loupe_x);
        set_if_changed!(loupe_y);
        set_if_changed!(rail_y);
        set_if_changed!(timeline_pct);
        set_if_changed!(frame_rev);
    }
}

/// Marker attached to the native `Image` inside the 1:1 corner loupe so
/// `FRAMES` playback can call `Mut::set_changed()` when pixels mutate in place.
#[mirui::component]
pub(crate) struct AssetLoupeImage;

pub(super) fn compute_snapshot(
    st: &mut AssetCanvasState,
    stage_rect: Rect,
    is_vector: bool,
) -> AssetCanvasSnapshot {
    st.viewport_rect = stage_rect;
    let dst_abs = recompute_asset_rect(st).unwrap_or_else(|| Rect::new(0, 0, 0, 0));
    let dst_local = Rect::new(
        dst_abs.x - stage_rect.x,
        dst_abs.y - stage_rect.y,
        dst_abs.w,
        dst_abs.h,
    );

    let (sprite_x, sprite_y, sprite_w, sprite_h) =
        if dst_local.w > Fixed::ZERO && dst_local.h > Fixed::ZERO {
            if is_vector {
                let pad = Fixed::from_int(VECTOR_HALO_PAD);
                (
                    dst_local.x - pad,
                    dst_local.y - pad,
                    dst_local.w + pad * Fixed::from_int(2),
                    dst_local.h + pad * Fixed::from_int(2),
                )
            } else {
                (
                    dst_local.x - Fixed::from_int(SPRITE_HALO_LEFT),
                    dst_local.y - Fixed::from_int(SPRITE_HALO_TOP),
                    dst_local.w + Fixed::from_int(SPRITE_HALO_LEFT + SPRITE_HALO_RIGHT),
                    dst_local.h + Fixed::from_int(SPRITE_HALO_TOP + SPRITE_HALO_BOTTOM),
                )
            }
        } else {
            (Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::ZERO)
        };

    let (hover_visible, hover_x, hover_y, hover_w, hover_h) = if !is_vector
        && st.effective_scale >= 3.0
        && let Some(sample) = st.hovered_pixel
        && let Some((src_w, src_h)) = st.asset_size
        && dst_local.w > Fixed::ZERO
        && dst_local.h > Fixed::ZERO
    {
        let sw = src_w.max(1);
        let sh = src_h.max(1);
        let px_w = dst_local.w.to_f32() / f32::from(sw);
        let px_h = dst_local.h.to_f32() / f32::from(sh);
        let cx = dst_local.x.to_f32() + (f32::from(sample.x) * px_w).floor();
        let cy = dst_local.y.to_f32() + (f32::from(sample.y) * px_h).floor();
        (
            true,
            Fixed::from_f32(cx),
            Fixed::from_f32(cy),
            Fixed::from_f32(px_w.ceil().max(2.0)),
            Fixed::from_f32(px_h.ceil().max(2.0)),
        )
    } else {
        (false, Fixed::ZERO, Fixed::ZERO, Fixed::ZERO, Fixed::ZERO)
    };

    let (loupe_visible, loupe_x, loupe_y) = if !is_vector
        && st.effective_scale >= 3.0
        && stage_rect.w.to_f32() >= 260.0
        && stage_rect.h.to_f32() >= 160.0
        && let Some((w, h)) = st.asset_size
        && w.max(1) <= 96
        && h.max(1) <= 96
    {
        let box_w = f32::from(w.max(1)).max(24.0) + 16.0;
        let box_h = f32::from(h.max(1)).max(24.0) + 16.0;
        let bottom_reserve = if st.frame_status.is_some() { 10.0 } else { 0.0 };
        let bx = (stage_rect.w.to_f32() - box_w - 14.0).floor().max(0.0);
        let by = (stage_rect.h.to_f32() - box_h - 14.0 - bottom_reserve)
            .floor()
            .max(0.0);
        (true, Fixed::from_f32(bx), Fixed::from_f32(by))
    } else {
        (false, Fixed::ZERO, Fixed::ZERO)
    };

    let rail_y = (stage_rect.h - Fixed::from_int(3)).max(Fixed::ZERO);

    let timeline_pct = match st.frame_status {
        Some((cur_1based, total, _)) if total > 1 => {
            let pct = ((cur_1based as f32 / total as f32).clamp(0.0, 1.0)) * 100.0;
            Fixed::from_f32(pct)
        }
        _ => Fixed::ZERO,
    };

    AssetCanvasSnapshot {
        backdrop: st.backdrop,
        pixel_grid: st.pixel_grid,
        effective_scale: Fixed::from_f32(st.effective_scale),
        sprite_x,
        sprite_y,
        sprite_w,
        sprite_h,
        hover_visible,
        hover_x,
        hover_y,
        hover_w,
        hover_h,
        loupe_visible,
        loupe_x,
        loupe_y,
        rail_y,
        timeline_pct,
        frame_rev: st.frame_rev,
    }
}

pub(super) fn initial_stage_rect(width: u16, height: u16, embedded_chrome: bool) -> Rect {
    let header_h = if embedded_chrome {
        EMBEDDED_HEADER_HEIGHT
    } else {
        0
    };
    Rect::new(
        0,
        header_h,
        i32::from(width),
        (i32::from(height) - header_h).max(0),
    )
}

pub(super) fn recompute_asset_rect(st: &mut AssetCanvasState) -> Option<Rect> {
    if st.viewport_rect.w <= Fixed::ZERO || st.viewport_rect.h <= Fixed::ZERO {
        return None;
    }
    let (sw, sh) = st
        .asset_extent
        .or_else(|| st.asset_size.map(|(w, h)| (f32::from(w), f32::from(h))))?;
    let (dst, scale) = compute_contain_rect(st.viewport_rect, sw, sh, st.zoom, st.pan_x, st.pan_y);
    st.asset_rect = dst;
    st.effective_scale = scale;
    Some(dst)
}

/// Draw a clipped transparency backdrop (`Checker`, `Dark`, or `Light`).
///
/// The checkerboard uses a cached `224×224` opaque RGBA tile anchored to
/// `(rect.x, rect.y)` so partial dirty repaints and fullscreen backdrops blit
/// via `memcpy` instead of emitting thousands of per-cell `Fill` commands.
pub(super) fn draw_backdrop(
    paint: &mut mirui::ui::view::PaintCtx<'_>,
    rect: Rect,
    backdrop: AssetBackdrop,
    theme: &Theme,
) {
    let Some(vis) = rect.intersect(&paint.clip()) else {
        return;
    };
    let transform = paint.transform();
    let quad = paint.quad();
    match backdrop {
        AssetBackdrop::Dark => {
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color: theme.resolve(BACKDROP_DARK),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
        AssetBackdrop::Light => {
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color: theme.resolve(BACKDROP_LIGHT),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
        AssetBackdrop::Checker => {
            let light = theme.resolve(CHECKER_A);
            let dark = theme.resolve(CHECKER_B);
            let ox = rect.x.to_int();
            let oy = rect.y.to_int();
            let vx0 = vis.x.floor().to_int();
            let vy0 = vis.y.floor().to_int();
            let vx1 = (vis.x + vis.w).ceil().to_int();
            let vy1 = (vis.y + vis.h).ceil().to_int();
            if vx1 <= vx0 || vy1 <= vy0 {
                return;
            }
            CHECKER_TILE.with(|cell| {
                let mut guard = cell.borrow_mut();
                let needs_build = !matches!(
                    guard.as_ref(),
                    Some(t) if t.light == light && t.dark == dark
                );
                if needs_build {
                    *guard = CheckerTile::new(light, dark);
                }
                if let Some(tile) = guard.as_ref() {
                    let tx0 = (vx0 - ox).div_euclid(CHECKER_TILE_PX);
                    let ty0 = (vy0 - oy).div_euclid(CHECKER_TILE_PX);
                    let tx1 = (vx1 - ox - 1).div_euclid(CHECKER_TILE_PX);
                    let ty1 = (vy1 - oy - 1).div_euclid(CHECKER_TILE_PX);
                    let tile_size = Point {
                        x: Fixed::from_int(CHECKER_TILE_PX),
                        y: Fixed::from_int(CHECKER_TILE_PX),
                    };
                    for ty in ty0..=ty1 {
                        let py = Fixed::from_int(oy + ty * CHECKER_TILE_PX);
                        for tx in tx0..=tx1 {
                            let px = Fixed::from_int(ox + tx * CHECKER_TILE_PX);
                            paint.draw(&DrawCommand::Blit {
                                pos: Point { x: px, y: py },
                                size: tile_size,
                                transform,
                                quad,
                                texture: &tile.texture,
                                opa: 255,
                                radius: Fixed::ZERO,
                                composite: CompositeMode::SourceOver,
                            });
                        }
                    }
                    return;
                }
                // Fallback if aligned tile allocation failed.
                paint.draw(&DrawCommand::Fill {
                    area: vis,
                    transform,
                    quad,
                    color: dark,
                    radius: Fixed::ZERO,
                    opa: 255,
                });
            });
        }
    }
}

/// Compute aspect-ratio-preserving display bounds `(rect, effective_scale)` for
/// a `src_w × src_h` asset inside `canvas_rect`.
///
/// In `AutoFit` mode, small pixel-art assets (`fit_scale >= 2.0`) snap to an
/// exact integer multiple (`fit_scale.floor()`) so every source pixel renders
/// as a crisp uniform square with zero mixel distortion.
pub(super) fn compute_contain_rect(
    canvas_rect: Rect,
    src_w: f32,
    src_h: f32,
    zoom: AssetZoom,
    pan_x: f32,
    pan_y: f32,
) -> (Rect, f32) {
    let cw = canvas_rect.w.to_f32().max(1.0);
    let ch = canvas_rect.h.to_f32().max(1.0);
    let pad = if cw < 180.0 || ch < 140.0 { 12.0 } else { 28.0 };
    compute_contain_rect_padded(canvas_rect, src_w, src_h, pad, zoom, pan_x, pan_y)
}

pub(super) fn compute_contain_rect_padded(
    canvas_rect: Rect,
    src_w: f32,
    src_h: f32,
    pad: f32,
    zoom: AssetZoom,
    pan_x: f32,
    pan_y: f32,
) -> (Rect, f32) {
    let cw = canvas_rect.w.to_f32().max(1.0);
    let ch = canvas_rect.h.to_f32().max(1.0);
    let sw = src_w.max(1.0);
    let sh = src_h.max(1.0);
    let avail_w = (cw - pad * 2.0).max(8.0);
    let avail_h = (ch - pad * 2.0).max(8.0);

    let scale = match zoom {
        AssetZoom::AutoFit => {
            let raw = (avail_w / sw).min(avail_h / sh);
            if raw >= 2.0 {
                raw.floor().clamp(1.0, 32.0)
            } else {
                raw.clamp(0.1, 32.0)
            }
        }
        AssetZoom::Fixed(z) => z.clamp(0.25, 32.0),
    };

    let vis_w = (sw * scale).round().max(1.0);
    let vis_h = (sh * scale).round().max(1.0);
    let cx = canvas_rect.x.to_f32() + cw * 0.5 + pan_x;
    let cy = canvas_rect.y.to_f32() + ch * 0.5 + pan_y;
    let x = (cx - vis_w * 0.5).floor();
    let y = (cy - vis_h * 0.5).floor();
    (
        Rect::new(
            Fixed::from_f32(x),
            Fixed::from_f32(y),
            Fixed::from_f32(vis_w),
            Fixed::from_f32(vis_h),
        ),
        scale,
    )
}

/// Sample one exact RGBA pixel `(r, g, b, a)` directly from a decoded `Texture`,
/// supporting both direct pixel formats and palette-indexed (`I1`/`I2`/`I4`/`I8`) textures.
pub(super) fn sample_texture_rgba(tex: &Texture<'_>, x: u16, y: u16) -> Option<(u8, u8, u8, u8)> {
    if x >= tex.width() || y >= tex.height() {
        return None;
    }
    let pixels = tex.read_pixels().ok()?;
    let color = pixels.get_pixel(i32::from(x), i32::from(y));
    Some((color.r, color.g, color.b, color.a))
}

/// Static stage backdrop (`Checker` / `Dark` / `Light`), isolated from sprite
/// pan/zoom/hover/frame updates so `PaintedCoverage` clips redraws to the
/// moved foreground regions.
#[mirui::component]
#[derive(Default)]
pub(crate) struct AssetBackdropView {
    #[property]
    pub(crate) backdrop: AssetBackdrop,
}

#[mirui::view(component = AssetBackdropView, name = "AssetBackdropView", priority = 40)]
pub(crate) fn asset_backdrop_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    draw_backdrop(paint, paint.rect(), comp.backdrop, &theme);
}

/// Tight `Position::Absolute` sprite artboard rendering elevation shadow, 1px
/// hairline frame, crisp texture blit, and optional true source-pixel grid
/// strictly inside its `ComputedRect`.
#[mirui::component]
#[derive(Default)]
pub(crate) struct AssetSpriteView {
    #[property]
    pub(crate) texture: Option<Handle<Texture<'static>>>,
    #[property]
    pub(crate) backdrop: AssetBackdrop,
    #[property]
    pub(crate) pixel_grid: bool,
    #[property]
    pub(crate) effective_scale: Fixed,
    #[property]
    pub(crate) frame_rev: u64,
}

#[mirui::view(component = AssetSpriteView, name = "AssetSpriteView", priority = 50)]
pub(crate) fn asset_sprite_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.frame_rev;
    let Some(tex) = comp.texture.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let dst = Rect::new(
        rect.x + Fixed::from_int(SPRITE_HALO_LEFT),
        rect.y + Fixed::from_int(SPRITE_HALO_TOP),
        (rect.w - Fixed::from_int(SPRITE_HALO_LEFT + SPRITE_HALO_RIGHT)).max(Fixed::ZERO),
        (rect.h - Fixed::from_int(SPRITE_HALO_TOP + SPRITE_HALO_BOTTOM)).max(Fixed::ZERO),
    );
    if dst.w <= Fixed::ZERO || dst.h <= Fixed::ZERO {
        return;
    }

    let clip = paint.clip();
    let transform = paint.transform();
    let quad = paint.quad();
    let shadow = theme.resolve(SHADOW);
    let border = theme.resolve(BORDER);
    let ink = theme.resolve(INK);

    // Subtle elevation halo + 1px hairline artboard frame so transparent icons have clear bounds.
    let shadow_rect = Rect::new(
        dst.x - Fixed::from_int(3),
        dst.y + Fixed::ONE,
        dst.w + Fixed::from_int(6),
        dst.h + Fixed::from_int(5),
    );
    let frame_outer = Rect::new(
        dst.x - Fixed::ONE,
        dst.y - Fixed::ONE,
        dst.w + Fixed::from_int(2),
        dst.h + Fixed::from_int(2),
    );
    if shadow_rect.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Fill {
            area: shadow_rect,
            transform,
            quad,
            color: shadow,
            radius: Fixed::from_int(4),
            opa: 72,
        });
    }
    if frame_outer.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Border {
            area: frame_outer,
            transform,
            quad,
            color: border.blend_with(ink, Fixed::from_f32(0.18)),
            width: Fixed::ONE,
            radius: Fixed::ZERO,
            opa: 170,
        });
    }

    // Crisp aspect-ratio-preserving texture blit.
    if dst.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Blit {
            pos: Point { x: dst.x, y: dst.y },
            size: Point { x: dst.w, y: dst.h },
            transform,
            quad,
            texture: tex,
            opa: 255,
            radius: Fixed::ZERO,
            composite: CompositeMode::SourceOver,
        });
    }

    // True source-pixel grid aligned strictly to `src_w × src_h` when zoomed >= 4×.
    let eff_scale = comp.effective_scale.to_f32();
    let src_w = tex.width().max(1);
    let src_h = tex.height().max(1);
    if comp.pixel_grid
        && eff_scale >= 4.0
        && let Some(vis) = dst.intersect(&clip)
    {
        let px_w = dst.w.to_f32() / f32::from(src_w);
        let px_h = dst.h.to_f32() / f32::from(src_h);
        let start_col = (((vis.x - dst.x).to_f32() / px_w).floor().max(1.0) as u16).min(src_w);
        let end_col = (((vis.x + vis.w - dst.x).to_f32() / px_w).ceil().max(0.0) as u16).min(src_w);
        let start_row = (((vis.y - dst.y).to_f32() / px_h).floor().max(1.0) as u16).min(src_h);
        let end_row = (((vis.y + vis.h - dst.y).to_f32() / px_h).ceil().max(0.0) as u16).min(src_h);
        let grid_color = match comp.backdrop {
            AssetBackdrop::Light => shadow,
            AssetBackdrop::Checker | AssetBackdrop::Dark => ink,
        };
        let grid_opa = if eff_scale >= 8.0 { 42 } else { 28 };
        for gx in start_col..end_col {
            let x = dst.x.to_f32() + (f32::from(gx) * px_w).round();
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(Fixed::from_f32(x), vis.y, Fixed::ONE, vis.h),
                transform,
                quad,
                color: grid_color,
                radius: Fixed::ZERO,
                opa: grid_opa,
            });
        }
        for gy in start_row..end_row {
            let y = dst.y.to_f32() + (f32::from(gy) * px_h).round();
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(vis.x, Fixed::from_f32(y), vis.w, Fixed::ONE),
                transform,
                quad,
                color: grid_color,
                radius: Fixed::ZERO,
                opa: grid_opa,
            });
        }
    }
}

/// Interactive Guest plugin handling native trackpad two-finger pan (`Wheel`),
/// pinch-to-zoom & `Cmd`/`Ctrl`+wheel zoom (`Pinch`), left-drag pan,
/// double-click Fit reset, live source-pixel eyedropper, and syncing
/// [`AssetCanvasState`] into [`AssetCanvasModel`].
pub(crate) struct AssetCanvasPlugin {
    control: AssetCanvasControl,
    model: Option<AssetCanvasModelHandle>,
    embedded_chrome: bool,
    is_vector: bool,
    last_synced: Option<AssetCanvasSnapshot>,
}

impl AssetCanvasPlugin {
    pub(crate) fn new(
        control: AssetCanvasControl,
        model: AssetCanvasModelHandle,
        embedded_chrome: bool,
        is_vector: bool,
        initial: AssetCanvasSnapshot,
    ) -> Self {
        Self {
            control,
            model: Some(model),
            embedded_chrome,
            is_vector,
            last_synced: Some(initial),
        }
    }

    #[cfg(test)]
    fn new_headless(control: AssetCanvasControl) -> Self {
        Self {
            control,
            model: None,
            embedded_chrome: false,
            is_vector: false,
            last_synced: None,
        }
    }
}

fn clamp_canvas_pan(st: &mut super::AssetCanvasState) {
    let vp_w = st.viewport_rect.w.to_f32().max(1.0);
    let vp_h = st.viewport_rect.h.to_f32().max(1.0);
    let (aw, ah) = st
        .asset_size
        .map(|(w, h)| {
            (
                f32::from(w) * st.effective_scale,
                f32::from(h) * st.effective_scale,
            )
        })
        .unwrap_or((st.asset_rect.w.to_f32(), st.asset_rect.h.to_f32()));
    let max_x = (vp_w * 0.5 + aw * 0.5 - 32.0).max(0.0);
    let max_y = (vp_h * 0.5 + ah * 0.5 - 32.0).max(0.0);
    st.pan_x = st.pan_x.clamp(-max_x, max_x);
    st.pan_y = st.pan_y.clamp(-max_y, max_y);
}

impl<B: Surface, F: RendererFactory<B>> Plugin<B, F> for AssetCanvasPlugin {
    fn build(&mut self, _app: &mut App<B, F>) {}

    fn pre_render(&mut self, world: &mut World) {
        let Some(model) = self.model.as_ref() else {
            return;
        };
        let stage_rect = world.resource::<DisplayInfo>().map(|display| {
            let (lw, lh) = display.viewport().logical_size();
            initial_stage_rect(lw, lh, self.embedded_chrome)
        });
        let snap = {
            let mut st = self.control.borrow_mut();
            let rect = stage_rect.unwrap_or(st.viewport_rect);
            compute_snapshot(&mut st, rect, self.is_vector)
        };
        if self.last_synced != Some(snap) {
            self.last_synced = Some(snap);
            model.apply_snapshot(snap);
        }
    }

    fn on_event(&mut self, _world: &mut World, event: &InputEvent) -> bool {
        let mut st = self.control.borrow_mut();
        match event {
            InputEvent::Pinch { delta, x, y } => {
                let d = delta.to_f32();
                if !d.is_finite() || d.abs() < 1e-4 {
                    return false;
                }
                let vp = st.viewport_rect;
                if vp.w <= Fixed::ZERO || vp.h <= Fixed::ZERO {
                    return false;
                }
                let px = x.to_f32();
                let py = y.to_f32();
                if px < vp.x.to_f32()
                    || py < vp.y.to_f32()
                    || px > (vp.x + vp.w).to_f32()
                    || py > (vp.y + vp.h).to_f32()
                {
                    return false;
                }
                let old_scale = st.effective_scale.max(0.1);
                let factor = d.clamp(-1.0, 1.0).exp();
                let new_scale = (old_scale * factor).clamp(0.25, 32.0);
                if (new_scale - old_scale).abs() < 1e-4 {
                    return true;
                }
                let cx = vp.x.to_f32() + vp.w.to_f32() * 0.5;
                let cy = vp.y.to_f32() + vp.h.to_f32() * 0.5;
                let ratio = new_scale / old_scale;
                st.pan_x = (px - cx) - ((px - cx) - st.pan_x) * ratio;
                st.pan_y = (py - cy) - ((py - cy) - st.pan_y) * ratio;
                st.zoom = AssetZoom::Fixed(new_scale);
                st.effective_scale = new_scale;
                clamp_canvas_pan(&mut st);
                let _ = recompute_asset_rect(&mut st);
                st.hovered_pixel = sample_hovered_pixel(&st, px, py);
                true
            }
            InputEvent::Wheel { dx, dy, x, y } => {
                let dx_f = dx.to_f32();
                let dy_f = dy.to_f32();
                if dx_f.abs() < 0.01 && dy_f.abs() < 0.01 {
                    return false;
                }
                let vp = st.viewport_rect;
                if vp.w <= Fixed::ZERO || vp.h <= Fixed::ZERO {
                    return false;
                }
                let px = x.to_f32();
                let py = y.to_f32();
                if px < vp.x.to_f32()
                    || py < vp.y.to_f32()
                    || px > (vp.x + vp.w).to_f32()
                    || py > (vp.y + vp.h).to_f32()
                {
                    return false;
                }
                if matches!(st.zoom, AssetZoom::AutoFit) {
                    st.zoom = AssetZoom::Fixed(st.effective_scale.max(0.25));
                }
                // Match native macOS trackpad natural scrolling (`wheel_delta` negates x and preserves y).
                st.pan_x -= dx_f;
                st.pan_y += dy_f;
                clamp_canvas_pan(&mut st);
                let _ = recompute_asset_rect(&mut st);
                st.hovered_pixel = sample_hovered_pixel(&st, px, py);
                true
            }
            InputEvent::PointerDown { x, y, .. } => {
                let px = x.to_f32();
                let py = y.to_f32();
                let vp = st.viewport_rect;
                if px < vp.x.to_f32()
                    || py < vp.y.to_f32()
                    || px > (vp.x + vp.w).to_f32()
                    || py > (vp.y + vp.h).to_f32()
                {
                    return false;
                }
                let now = Instant::now();
                if let Some((prev_t, prev_x, prev_y)) = st.last_click
                    && now.duration_since(prev_t).as_millis() <= 320
                    && (px - prev_x).abs() <= 6.0
                    && (py - prev_y).abs() <= 6.0
                {
                    st.last_click = None;
                    st.dragging = false;
                    st.reset_view();
                    let _ = recompute_asset_rect(&mut st);
                    st.hovered_pixel = sample_hovered_pixel(&st, px, py);
                    return true;
                }
                st.last_click = Some((now, px, py));
                st.dragging = true;
                st.drag_last = (px, py);
                true
            }
            InputEvent::PointerMove { x, y, .. } => {
                let px = x.to_f32();
                let py = y.to_f32();
                if st.dragging {
                    let dx = px - st.drag_last.0;
                    let dy = py - st.drag_last.1;
                    st.drag_last = (px, py);
                    if dx.abs() > 0.0 || dy.abs() > 0.0 {
                        // Promote AutoFit to Fixed(eff) when the user explicitly pans.
                        if matches!(st.zoom, AssetZoom::AutoFit) {
                            st.zoom = AssetZoom::Fixed(st.effective_scale.max(0.25));
                        }
                        st.pan_x += dx;
                        st.pan_y += dy;
                        clamp_canvas_pan(&mut st);
                        let _ = recompute_asset_rect(&mut st);
                    }
                }
                st.hovered_pixel = sample_hovered_pixel(&st, px, py);
                st.dragging
            }
            InputEvent::PointerUp { .. } | InputEvent::PointerCancel { .. } => {
                let was_dragging = st.dragging;
                st.dragging = false;
                was_dragging
            }
            _ => false,
        }
    }
}

fn sample_hovered_pixel(
    st: &super::AssetCanvasState,
    px: f32,
    py: f32,
) -> Option<AssetPixelSample> {
    let tex = st.active_texture.as_ref()?;
    let dst = st.asset_rect;
    if dst.w <= Fixed::ZERO || dst.h <= Fixed::ZERO {
        return None;
    }
    let rx = (px - dst.x.to_f32()) / dst.w.to_f32();
    let ry = (py - dst.y.to_f32()) / dst.h.to_f32();
    if !(0.0..1.0).contains(&rx) || !(0.0..1.0).contains(&ry) {
        return None;
    }
    let sx = ((rx * f32::from(tex.width())).floor() as u16).min(tex.width().saturating_sub(1));
    let sy = ((ry * f32::from(tex.height())).floor() as u16).min(tex.height().saturating_sub(1));
    let (r, g, b, a) = sample_texture_rgba(tex, sx, sy)?;
    Some(AssetPixelSample {
        x: sx,
        y: sy,
        r,
        g,
        b,
        a,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contain_rect_preserves_square_and_tall_aspect_ratios_with_integer_pixel_art_snap() {
        let canvas = Rect::new(0, 0, 640, 320);

        // 24x24 pixel-art icon inside 640x320 -> avail 584x264 -> raw 11.0 -> exact 11x = 264x264 square!
        let (sq, sq_scale) = compute_contain_rect(canvas, 24.0, 24.0, AssetZoom::AutoFit, 0.0, 0.0);
        assert_eq!(sq.w, sq.h, "square icon must stay strictly 1:1 square");
        assert_eq!(sq_scale, 11.0);
        assert_eq!(sq.w, Fixed::from_int(264));

        // 48x384 vertical tile strip inside 640x320 -> exact proportional 33x264, never stretched wide!
        let (tall, _) = compute_contain_rect(canvas, 48.0, 384.0, AssetZoom::AutoFit, 0.0, 0.0);
        let ratio = tall.h.to_f32() / tall.w.to_f32();
        assert!(
            (ratio - 8.0).abs() < 0.25,
            "expected 1:8 aspect, got {ratio}"
        );
    }

    #[test]
    fn sample_texture_rgba_and_save_png_handle_indexed_i4_palette_without_oob() {
        use mirx::image::ColorFormat as MirxFmt;
        use mirx::palette::ColorTableView;

        // 24x24 I4 indexed texture: stride = 12 bytes/row, 288 bytes total.
        let mut indices = vec![0u8; 24 * 12];
        // Pixel (20, 23) = high nibble 1, pixel (21, 23) = low nibble 3.
        indices[23 * 12 + 10] = 0x13;
        let mut palette = vec![0u8; 16 * 4];
        palette[4..8].copy_from_slice(&[10, 20, 30, 255]);
        palette[12..16].copy_from_slice(&[240, 128, 64, 200]);

        let table = ColorTableView::from_rgba_bytes(&palette).expect("valid 16-entry palette");
        let tex =
            Texture::from_indexed(&indices, 24, 24, MirxFmt::I4, table).expect("indexed texture");

        assert_eq!(sample_texture_rgba(&tex, 20, 23), Some((10, 20, 30, 255)));
        assert_eq!(sample_texture_rgba(&tex, 21, 23), Some((240, 128, 64, 200)));
        assert_eq!(sample_texture_rgba(&tex, 24, 23), None);

        let png_path = std::env::temp_dir().join("mircc_indexed_i4_export_test.png");
        mirui::preview::save_png(&png_path, &tex).expect("save_png must support indexed textures");
        let png = std::fs::read(&png_path).expect("read exported PNG");
        let _ = std::fs::remove_file(&png_path);
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(u32::from_be_bytes([png[16], png[17], png[18], png[19]]), 24);
        assert_eq!(u32::from_be_bytes([png[20], png[21], png[22], png[23]]), 24);
    }

    #[test]
    fn trackpad_wheel_pans_in_2d_and_pinch_zooms_around_cursor() {
        use mirui::app::plugin::Plugin;
        use mirui::ecs::World;
        use mirui::render::factory::SwRendererFactory;
        use mirui::surface::framebuf::FramebufSurface;

        let ctrl: AssetCanvasControl = std::rc::Rc::new(std::cell::RefCell::new(
            crate::preview::assets::AssetCanvasState {
                viewport_rect: Rect::new(0, 0, 800, 520),
                asset_rect: Rect::new(200, 60, 400, 400),
                asset_size: Some((24, 24)),
                effective_scale: 16.0,
                ..Default::default()
            },
        ));
        let mut plugin = AssetCanvasPlugin::new_headless(std::rc::Rc::clone(&ctrl));
        let mut world = World::new();

        type TestSurf = FramebufSurface<crate::preview::assets::GuestFlushCb>;

        // Two-finger swipe right (dx = -30) and down (dy = +20) -> pan_x += 30, pan_y += 20.
        let handled = <AssetCanvasPlugin as Plugin<TestSurf, SwRendererFactory>>::on_event(
            &mut plugin,
            &mut world,
            &InputEvent::Wheel {
                dx: Fixed::from_int(-30),
                dy: Fixed::from_int(20),
                x: Fixed::from_int(400),
                y: Fixed::from_int(260),
            },
        );
        assert!(handled);
        {
            let st = ctrl.borrow();
            assert!((st.pan_x - 30.0).abs() < 0.01);
            assert!((st.pan_y - 20.0).abs() < 0.01);
            assert!(matches!(st.zoom, AssetZoom::Fixed(z) if (z - 16.0).abs() < 0.01));
        }

        // Two-finger pinch zoom-out (delta = -0.5 -> scale = 16 * exp(-0.5) ~= 9.704).
        let handled_pinch = <AssetCanvasPlugin as Plugin<TestSurf, SwRendererFactory>>::on_event(
            &mut plugin,
            &mut world,
            &InputEvent::Pinch {
                delta: Fixed::from_f32(-0.5),
                x: Fixed::from_int(400),
                y: Fixed::from_int(260),
            },
        );
        assert!(handled_pinch);
        let st = ctrl.borrow();
        let expected = 16.0 * (-0.5f32).exp();
        assert!(
            (st.effective_scale - expected).abs() < 0.05,
            "expected ~{expected}, got {}",
            st.effective_scale
        );
    }
}
