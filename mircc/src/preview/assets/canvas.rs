//! Aspect-ratio-preserving, pixel-art-aware asset inspection canvas with
//! clipped backdrop rendering, integer auto-zoom, cursor-anchored wheel zoom,
//! drag-to-pan, double-click Fit reset, true source-pixel grid & eyedropper,
//! and an automatic 1:1 actual-size loupe for small sprites/icons.

use std::time::Instant;

use mirui::app::App;
use mirui::app::plugin::Plugin;
use mirui::core::cache::Handle;
use mirui::ecs::World;
use mirui::input::event::input::InputEvent;
use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::render::factory::RendererFactory;
use mirui::render::texture::Texture;
use mirui::surface::Surface;
use mirui::types::{Fixed, Point, Rect};
use mirui::ui::theme::Theme;

use super::{AssetBackdrop, AssetCanvasControl, AssetPixelSample, AssetZoom};
use crate::preview::hud::style::{
    BACKDROP_DARK, BACKDROP_LIGHT, BORDER, CHECKER_A, CHECKER_B, CHROME, INFO, INK, PRIMARY, SHADOW,
};

/// Resource wrapper stored inside Guest `App` so the reactive sync system can
/// mirror Host/plugin `AssetCanvasState::rev` into `AssetCanvasView` with zero
/// Guest rebuilds.
pub(crate) struct AssetControlRes(pub(crate) AssetCanvasControl);

/// Draw a clipped transparency backdrop (`Checker`, `Dark`, or `Light`) using
/// half the draw calls of a naive checkerboard by filling the base color once.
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
            let cell = 14i32;
            let light = theme.resolve(CHECKER_A);
            let dark = theme.resolve(CHECKER_B);
            // Fill the clipped region with `dark` once, then paint only alternating `light` cells.
            paint.draw(&DrawCommand::Fill {
                area: vis,
                transform,
                quad,
                color: dark,
                radius: Fixed::ZERO,
                opa: 255,
            });
            let ox = rect.x.to_int();
            let oy = rect.y.to_int();
            let vx0 = vis.x.floor().to_int();
            let vy0 = vis.y.floor().to_int();
            let vx1 = (vis.x + vis.w).ceil().to_int();
            let vy1 = (vis.y + vis.h).ceil().to_int();
            let col0 = ((vx0 - ox).max(0)) / cell;
            let row0 = ((vy0 - oy).max(0)) / cell;
            let col1 = ((vx1 - ox).max(0) + cell - 1) / cell;
            let row1 = ((vy1 - oy).max(0) + cell - 1) / cell;
            for row in row0..row1 {
                let py = oy + row * cell;
                let y0 = py.max(vy0);
                let y1 = (py + cell).min(vy1);
                if y1 <= y0 {
                    continue;
                }
                // Advance directly by 2 columns on matching parity.
                let first_col = if (row + col0) & 1 == 0 {
                    col0
                } else {
                    col0 + 1
                };
                let mut col = first_col;
                while col < col1 {
                    let px = ox + col * cell;
                    let x0 = px.max(vx0);
                    let x1 = (px + cell).min(vx1);
                    if x1 > x0 {
                        paint.draw(&DrawCommand::Fill {
                            area: Rect::new(x0, y0, x1 - x0, y1 - y0),
                            transform,
                            quad,
                            color: light,
                            radius: Fixed::ZERO,
                            opa: 255,
                        });
                    }
                    col += 2;
                }
            }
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

#[mirui::component]
#[derive(Default)]
pub(crate) struct AssetCanvasView {
    #[property]
    pub(crate) texture: Option<Handle<Texture<'static>>>,
    #[property]
    pub(crate) control: Option<AssetCanvasControl>,
    #[property]
    pub(crate) rev: u64,
}

#[mirui::system(order = Animation)]
pub(crate) fn asset_canvas_sync_system(
    control: res!(AssetControlRes),
    canvases: query!(mut AssetCanvasView),
) {
    let target_rev = control.0.borrow().rev;
    for canvas in canvases {
        if canvas.rev != target_rev {
            canvas.rev = target_rev;
        }
    }
}

#[mirui::view(component = AssetCanvasView, name = "AssetCanvasView", priority = 50)]
pub(crate) fn asset_canvas_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.rev;
    let Some(control) = comp.control.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let clip = paint.clip();

    let (backdrop, zoom, pan_x, pan_y, pixel_grid, hovered, frame_status) = {
        let st = control.borrow();
        (
            st.backdrop,
            st.zoom,
            st.pan_x,
            st.pan_y,
            st.pixel_grid,
            st.hovered_pixel,
            st.frame_status,
        )
    };

    draw_backdrop(paint, rect, backdrop, &theme);

    let Some(tex) = comp.texture.as_ref() else {
        return;
    };
    let src_w = tex.width().max(1);
    let src_h = tex.height().max(1);
    let (dst, eff_scale) =
        compute_contain_rect(rect, f32::from(src_w), f32::from(src_h), zoom, pan_x, pan_y);

    {
        let mut st = control.borrow_mut();
        st.viewport_rect = rect;
        st.asset_rect = dst;
        st.effective_scale = eff_scale;
        st.asset_size = Some((src_w, src_h));
    }

    let transform = paint.transform();
    let quad = paint.quad();
    let shadow = theme.resolve(SHADOW);
    let border = theme.resolve(BORDER);
    let ink = theme.resolve(INK);
    let info = theme.resolve(INFO);

    // Subtle elevation halo + 1px hairline artboard frame so transparent icons have clear bounds.
    let frame_outer = Rect::new(
        dst.x - Fixed::ONE,
        dst.y - Fixed::ONE,
        dst.w + Fixed::from_int(2),
        dst.h + Fixed::from_int(2),
    );
    if frame_outer.intersect(&clip).is_some() {
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(
                dst.x - Fixed::from_int(3),
                dst.y + Fixed::ONE,
                dst.w + Fixed::from_int(6),
                dst.h + Fixed::from_int(5),
            ),
            transform,
            quad,
            color: shadow,
            radius: Fixed::from_int(4),
            opa: 72,
        });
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
    if pixel_grid
        && eff_scale >= 4.0
        && let Some(vis) = dst.intersect(&clip)
    {
        let px_w = dst.w.to_f32() / f32::from(src_w);
        let px_h = dst.h.to_f32() / f32::from(src_h);
        let start_col = (((vis.x - dst.x).to_f32() / px_w).floor().max(1.0) as u16).min(src_w);
        let end_col = (((vis.x + vis.w - dst.x).to_f32() / px_w).ceil().max(0.0) as u16).min(src_w);
        let start_row = (((vis.y - dst.y).to_f32() / px_h).floor().max(1.0) as u16).min(src_h);
        let end_row = (((vis.y + vis.h - dst.y).to_f32() / px_h).ceil().max(0.0) as u16).min(src_h);
        let grid_color = match backdrop {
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

    // Highlight the exact source pixel cell under the pointer when zoomed in >= 3×.
    if let Some(sample) = hovered
        && eff_scale >= 3.0
    {
        let px_w = dst.w.to_f32() / f32::from(src_w);
        let px_h = dst.h.to_f32() / f32::from(src_h);
        let cx = dst.x.to_f32() + (f32::from(sample.x) * px_w).floor();
        let cy = dst.y.to_f32() + (f32::from(sample.y) * px_h).floor();
        let cell = Rect::new(
            Fixed::from_f32(cx),
            Fixed::from_f32(cy),
            Fixed::from_f32(px_w.ceil().max(2.0)),
            Fixed::from_f32(px_h.ceil().max(2.0)),
        );
        if cell.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Border {
                area: cell,
                transform,
                quad,
                color: info,
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 230,
            });
        }
    }

    // Automatic 1:1 actual-size corner loupe for small icons/sprites when magnified >= 3×.
    if src_w <= 96
        && src_h <= 96
        && eff_scale >= 3.0
        && rect.w.to_f32() >= 260.0
        && rect.h.to_f32() >= 160.0
    {
        let pad = 8.0;
        let box_w = f32::from(src_w).max(24.0) + pad * 2.0;
        let box_h = f32::from(src_h).max(24.0) + pad * 2.0;
        let margin = 14.0;
        let bottom_reserve = if frame_status.is_some() { 10.0 } else { 0.0 };
        let bx = (rect.x.to_f32() + rect.w.to_f32() - box_w - margin).floor();
        let by = (rect.y.to_f32() + rect.h.to_f32() - box_h - margin - bottom_reserve).floor();
        let loupe_rect = Rect::new(
            Fixed::from_f32(bx),
            Fixed::from_f32(by),
            Fixed::from_f32(box_w),
            Fixed::from_f32(box_h),
        );
        if loupe_rect.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Fill {
                area: loupe_rect,
                transform,
                quad,
                color: theme.resolve(CHROME),
                radius: Fixed::from_int(7),
                opa: 235,
            });
            paint.draw(&DrawCommand::Border {
                area: loupe_rect,
                transform,
                quad,
                color: border,
                width: Fixed::ONE,
                radius: Fixed::from_int(7),
                opa: 220,
            });
            let ix = bx + ((box_w - f32::from(src_w)) * 0.5).floor();
            let iy = by + ((box_h - f32::from(src_h)) * 0.5).floor();
            paint.draw(&DrawCommand::Blit {
                pos: Point {
                    x: Fixed::from_f32(ix),
                    y: Fixed::from_f32(iy),
                },
                size: Point {
                    x: Fixed::from_int(i32::from(src_w)),
                    y: Fixed::from_int(i32::from(src_h)),
                },
                transform,
                quad,
                texture: tex,
                opa: 255,
                radius: Fixed::ZERO,
                composite: CompositeMode::SourceOver,
            });
        }
    }

    // Minimal timeline progress rail along the bottom edge for animated `FRAMES` chunks.
    if let Some((cur_1based, total, _fps)) = frame_status
        && total > 1
    {
        let rail_h = Fixed::from_int(3);
        let rail_y = rect.y + rect.h - rail_h;
        let rail = Rect::new(rect.x, rail_y, rect.w, rail_h);
        if rail.intersect(&clip).is_some() {
            paint.draw(&DrawCommand::Fill {
                area: rail,
                transform,
                quad,
                color: border,
                radius: Fixed::ZERO,
                opa: 180,
            });
            let frac = (cur_1based as f32 / total as f32).clamp(0.0, 1.0);
            let fill_w = Fixed::from_f32((rect.w.to_f32() * frac).round().max(2.0));
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(rect.x, rail_y, fill_w, rail_h),
                transform,
                quad,
                color: theme.resolve(PRIMARY),
                radius: Fixed::ZERO,
                opa: 255,
            });
        }
    }
}

/// Interactive Guest plugin handling native trackpad two-finger pan (`Wheel`),
/// pinch-to-zoom & `Cmd`/`Ctrl`+wheel zoom (`Pinch`), left-drag pan,
/// double-click Fit reset, and live source-pixel eyedropper on `IMAGE`/`FRAMES`/`VECTOR`.
pub(crate) struct AssetCanvasPlugin {
    control: AssetCanvasControl,
}

impl AssetCanvasPlugin {
    pub(crate) fn new(control: AssetCanvasControl) -> Self {
        Self { control }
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
                st.bump();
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
                st.bump();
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
                let mut repaint_canvas = false;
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
                        repaint_canvas = true;
                    }
                }

                let next_hover = sample_hovered_pixel(&st, px, py);
                if st.hovered_pixel != next_hover {
                    st.hovered_pixel = next_hover;
                    // Only repaint the full Guest canvas when the hovered-cell border is visible.
                    if st.effective_scale >= 3.0 {
                        repaint_canvas = true;
                    }
                }
                if repaint_canvas {
                    st.bump();
                }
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
        let mut plugin = AssetCanvasPlugin::new(std::rc::Rc::clone(&ctrl));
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
