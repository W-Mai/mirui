//! Studio stage canvas split into two dirty-isolated views:
//!
//! - [`StageBackdropView`]: dot-grid backdrop, 3-layer ambient elevation shadow,
//!   dual-rim specular bezel, and corner registration ticks. Bound only to stage
//!   geometry/spring properties (`vis_x/y/w/h`, `bezel_alpha`), never `frame_rev`,
//!   and short-circuits immediately when `paint.clip()` lies inside the opaque
//!   Guest viewport.
//! - [`GuestViewportView`]: exact Guest rect blit + optional pixel-boundary grid
//!   and eyedropper cell overlay. Bound to `frame_rev` so 120 Hz Guest updates
//!   damage and repaint only the Guest pixels, never the backdrop or shadows.

use std::cell::RefCell;
use std::rc::Rc;

use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::types::{Fixed, Point, Rect};
use mirui::ui::theme::Theme;

use super::state::SharedHostState;
use super::style::{BORDER, CANVAS, INFO, INK, MUTED, SHADOW};

#[mirui::component]
#[derive(Default)]
pub(crate) struct StageBackdropView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    #[property]
    pub(crate) vis_x: Fixed,
    #[property]
    pub(crate) vis_y: Fixed,
    #[property]
    pub(crate) vis_w: Fixed,
    #[property]
    pub(crate) vis_h: Fixed,
    /// Spring-animated bezel / dot-grid opacity (`0.0` Free ↔ `1.0` Locked).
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

#[mirui::view(component = StageBackdropView, name = "StageBackdropView", priority = 50)]
pub(crate) fn stage_backdrop_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let bezel_alpha = comp.bezel_alpha.to_f32().clamp(0.0, 1.0);
    if bezel_alpha <= 0.02 {
        return;
    }
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let clip = paint.clip();

    let stage_w = rect.w.to_f32().max(1.0);
    let stage_h = rect.h.to_f32().max(1.0);
    let dw = if comp.vis_w > Fixed::ZERO {
        comp.vis_w.to_f32().min(stage_w).max(1.0)
    } else {
        stage_w
    };
    let dh = if comp.vis_h > Fixed::ZERO {
        comp.vis_h.to_f32().min(stage_h).max(1.0)
    } else {
        stage_h
    };
    let dst = Rect::new(
        rect.x + comp.vis_x,
        rect.y + comp.vis_y,
        Fixed::from_f32(dw),
        Fixed::from_f32(dh),
    );

    // Steady-state Guest ticks only damage `GuestViewportView` (`dst`). Skip all
    // dot-grid, shadow, bezel, and tick work when the dirty clip is completely
    // covered by the opaque Guest frame.
    let has_frame = shared.borrow().frame.is_some();
    if has_frame
        && clip.x >= dst.x
        && clip.y >= dst.y
        && clip.x + clip.w <= dst.x + dst.w
        && clip.y + clip.h <= dst.y + dst.h
    {
        return;
    }

    let surface = theme.resolve(CANVAS);
    let outline = theme.resolve(BORDER);
    let ink = theme.resolve(INK);
    let muted = theme.resolve(MUTED);
    let shadow = theme.resolve(SHADOW);

    // Subtle Studio dot-grid backdrop clipped strictly to `paint.clip()` and
    // skipping dots occluded behind the opaque Guest viewport.
    if let Some(vis) = rect.intersect(&clip) {
        let dot_step = 20i32;
        let x0 = rect.x.to_int();
        let y0 = rect.y.to_int();
        let vx0 = vis.x.floor().to_int();
        let vy0 = vis.y.floor().to_int();
        let vx1 = (vis.x + vis.w).ceil().to_int();
        let vy1 = (vis.y + vis.h).ceil().to_int();
        let gx0 = dst.x.to_int();
        let gy0 = dst.y.to_int();
        let gx1 = (dst.x + dst.w).to_int();
        let gy1 = (dst.y + dst.h).to_int();

        let first_x = x0 + dot_step / 2;
        let first_y = y0 + dot_step / 2;
        let start_x = if vx0 > first_x {
            first_x + ((vx0 - first_x + dot_step - 1) / dot_step) * dot_step
        } else {
            first_x
        };
        let start_y = if vy0 > first_y {
            first_y + ((vy0 - first_y + dot_step - 1) / dot_step) * dot_step
        } else {
            first_y
        };
        let dot_color = surface.blend_with(outline, Fixed::from_f32(0.75));
        let dot_opa = (bezel_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        let transform = paint.transform();
        let quad = paint.quad();
        let mut py = start_y;
        while py < vy1 {
            let row_in_guest = has_frame && py >= gy0 && py < gy1;
            let mut px = start_x;
            while px < vx1 {
                if !row_in_guest || px < gx0 || px >= gx1 {
                    paint.draw(&DrawCommand::Fill {
                        area: Rect::new(px, py, 1, 1),
                        transform,
                        quad,
                        color: dot_color,
                        radius: Fixed::ZERO,
                        opa: dot_opa,
                    });
                }
                px += dot_step;
            }
            py += dot_step;
        }
    }

    let scale_opa =
        |base: u8| -> u8 { (f32::from(base) * bezel_alpha).round().clamp(0.0, 255.0) as u8 };

    // 3-layer diffused ambient studio elevation shadow behind the viewport frame.
    let shadow_outer = Rect::new(
        dst.x - Fixed::from_int(10),
        dst.y - Fixed::from_int(2),
        dst.w + Fixed::from_int(20),
        dst.h + Fixed::from_int(20),
    );
    if shadow_outer.intersect(&clip).is_some() {
        let transform = paint.transform();
        let quad = paint.quad();
        for (ox, oy, ew, eh, rad, opa) in [
            (10, 6, 20, 20, 12, 56u8),
            (6, 3, 12, 12, 8, 96u8),
            (3, 1, 6, 6, 5, 148u8),
        ] {
            let area = Rect::new(
                dst.x - Fixed::from_int(ox),
                dst.y - Fixed::from_int(oy - 4),
                dst.w + Fixed::from_int(ew),
                dst.h + Fixed::from_int(eh),
            );
            if area.intersect(&clip).is_some() {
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

    // Precision dual-rim bezel + subtle specular top catch-light.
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
        let transform = paint.transform();
        let quad = paint.quad();
        paint.draw(&DrawCommand::Fill {
            area: bezel_outer,
            transform,
            quad,
            color: bezel_base,
            radius: Fixed::from_int(3),
            opa: scale_opa(255),
        });
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(
                dst.x - Fixed::ONE,
                dst.y - Fixed::ONE,
                dst.w + Fixed::from_int(2),
                dst.h + Fixed::from_int(2),
            ),
            transform,
            quad,
            color: bezel_rim,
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
        let transform = paint.transform();
        let quad = paint.quad();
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
    let dst = paint.rect();
    let mut state = shared.borrow_mut();
    state.guest_rect = dst;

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
        let px_w = dst.w.to_f32() / f32::from(gw.max(1));
        let px_h = dst.h.to_f32() / f32::from(gh.max(1));
        let transform = paint.transform();
        let quad = paint.quad();
        if px_w >= 3.0 && px_h >= 3.0 {
            let grid_color = theme.resolve(INK);
            for gx in 1..gw {
                let x = dst.x.to_f32() + (f32::from(gx) * px_w).round();
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(Fixed::from_f32(x), dst.y, Fixed::ONE, dst.h),
                    transform,
                    quad,
                    color: grid_color,
                    radius: Fixed::ZERO,
                    opa: 26,
                });
            }
            for gy in 1..gh {
                let y = dst.y.to_f32() + (f32::from(gy) * px_h).round();
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(dst.x, Fixed::from_f32(y), dst.w, Fixed::ONE),
                    transform,
                    quad,
                    color: grid_color,
                    radius: Fixed::ZERO,
                    opa: 26,
                });
            }
        }
        if let Some((gx, gy, _, _, _)) = state.eyedropper
            && px_w >= 2.0
            && px_h >= 2.0
        {
            let cx = dst.x.to_f32() + (f32::from(gx) * px_w).floor();
            let cy = dst.y.to_f32() + (f32::from(gy) * px_h).floor();
            paint.draw(&DrawCommand::Border {
                area: Rect::new(
                    Fixed::from_f32(cx),
                    Fixed::from_f32(cy),
                    Fixed::from_f32(px_w.ceil().max(2.0)),
                    Fixed::from_f32(px_h.ceil().max(2.0)),
                ),
                transform,
                quad,
                color: theme.resolve(INFO),
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 220,
            });
        }
    }
}
