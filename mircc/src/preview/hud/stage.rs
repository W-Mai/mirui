//! Studio stage canvas (`GuestStageView`): dot-grid backdrop, 3-layer ambient
//! elevation shadow, dual-rim specular bezel, corner registration ticks,
//! pixel grid overlay, and live eyedropper highlight cell.
//!
//! Viewport geometry `(vis_w, vis_h)` and `bezel_alpha` are animated directly
//! by `mirui`'s declarative `animate: (... = SNAPPY)` property animation system,
//! and all stage colors resolve from `res!(Theme)` (`ColorToken`).

use std::cell::RefCell;
use std::rc::Rc;

use mirui::render::command::{CompositeMode, DrawCommand};
use mirui::types::{Fixed, Point, Rect};
use mirui::ui::theme::Theme;

use super::state::SharedHostState;
use super::style::{BORDER, CANVAS, INFO, INK, MUTED, SHADOW};

#[mirui::component]
#[derive(Default)]
pub(crate) struct GuestStageView {
    #[property]
    pub(crate) state: Option<Rc<RefCell<SharedHostState>>>,
    /// Reactive revision counter bound from `PreviewHud::frame_rev` so Guest
    /// pixel updates mark this widget dirty through mirui's reactive graph.
    #[property]
    pub(crate) rev: u64,
    /// Spring-animated displayed Guest width driven by `mirui::anim::SNAPPY`.
    #[property]
    pub(crate) vis_w: Fixed,
    /// Spring-animated displayed Guest height driven by `mirui::anim::SNAPPY`.
    #[property]
    pub(crate) vis_h: Fixed,
    /// Spring-animated bezel / dot-grid opacity (`0.0` Free ↔ `1.0` Locked).
    #[property]
    pub(crate) bezel_alpha: Fixed,
}

#[mirui::view(component = GuestStageView, name = "GuestStageView", priority = 50)]
pub(crate) fn guest_stage_view(comp: component!(), paint: paint!(), theme: res!(Theme)) {
    let _ = comp.rev;
    let Some(shared) = comp.state.as_ref() else {
        return;
    };
    let rect = paint.rect();
    let mut state = shared.borrow_mut();

    let surface = theme.resolve(CANVAS);
    let outline = theme.resolve(BORDER);
    let ink = theme.resolve(INK);
    let muted = theme.resolve(MUTED);
    let shadow = theme.resolve(SHADOW);
    let info = theme.resolve(INFO);

    let stage_w = rect.w.to_f32().max(1.0);
    let stage_h = rect.h.to_f32().max(1.0);
    let vis_w = if comp.vis_w > Fixed::ZERO {
        comp.vis_w.to_f32().min(stage_w).max(1.0)
    } else {
        stage_w
    };
    let vis_h = if comp.vis_h > Fixed::ZERO {
        comp.vis_h.to_f32().min(stage_h).max(1.0)
    } else {
        stage_h
    };
    let bezel_alpha = comp.bezel_alpha.to_f32().clamp(0.0, 1.0);

    // Subtle Studio dot-grid backdrop fading smoothly with the spring-driven bezel alpha.
    if bezel_alpha > 0.02 {
        let dot_step = 20i32;
        let x0 = rect.x.to_int();
        let y0 = rect.y.to_int();
        let w = rect.w.to_int().max(0);
        let h = rect.h.to_int().max(0);
        let dot_color = surface.blend_with(outline, Fixed::from_f32(0.75));
        let dot_opa = (bezel_alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        let mut py = y0 + dot_step / 2;
        while py < y0 + h {
            let mut px = x0 + dot_step / 2;
            while px < x0 + w {
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(px, py, 1, 1),
                    transform: paint.transform(),
                    quad: paint.quad(),
                    color: dot_color,
                    radius: Fixed::ZERO,
                    opa: dot_opa,
                });
                px += dot_step;
            }
            py += dot_step;
        }
    }

    let dw = vis_w.round().max(1.0);
    let dh = vis_h.round().max(1.0);
    let dx = rect.x.to_f32() + ((stage_w - dw) * 0.5).floor();
    let dy = rect.y.to_f32() + ((stage_h - dh) * 0.5).floor();
    let dst = Rect::new(
        Fixed::from_f32(dx),
        Fixed::from_f32(dy),
        Fixed::from_f32(dw),
        Fixed::from_f32(dh),
    );
    state.guest_rect = dst;

    if bezel_alpha > 0.02 {
        let scale_opa =
            |base: u8| -> u8 { (f32::from(base) * bezel_alpha).round().clamp(0.0, 255.0) as u8 };

        // 3-layer diffused ambient studio elevation shadow behind the viewport frame.
        for (ox, oy, ew, eh, rad, opa) in [
            (10, 6, 20, 20, 12, 56u8),
            (6, 3, 12, 12, 8, 96u8),
            (3, 1, 6, 6, 5, 148u8),
        ] {
            paint.draw(&DrawCommand::Fill {
                area: Rect::new(
                    dst.x - Fixed::from_int(ox),
                    dst.y - Fixed::from_int(oy - 4),
                    dst.w + Fixed::from_int(ew),
                    dst.h + Fixed::from_int(eh),
                ),
                transform: paint.transform(),
                quad: paint.quad(),
                color: shadow,
                radius: Fixed::from_int(rad),
                opa: scale_opa(opa),
            });
        }

        // Precision dual-rim bezel + subtle specular top catch-light.
        let bezel_base = surface.blend_with(shadow, Fixed::from_f32(0.50));
        let bezel_rim = outline.blend_with(ink, Fixed::from_f32(0.08));
        let bezel_catch = outline.blend_with(ink, Fixed::from_f32(0.28));
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(
                dst.x - Fixed::from_int(2),
                dst.y - Fixed::from_int(2),
                dst.w + Fixed::from_int(4),
                dst.h + Fixed::from_int(4),
            ),
            transform: paint.transform(),
            quad: paint.quad(),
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
            transform: paint.transform(),
            quad: paint.quad(),
            color: bezel_rim,
            radius: Fixed::from_int(2),
            opa: scale_opa(255),
        });
        paint.draw(&DrawCommand::Fill {
            area: Rect::new(dst.x, dst.y - Fixed::ONE, dst.w, Fixed::ONE),
            transform: paint.transform(),
            quad: paint.quad(),
            color: bezel_catch,
            radius: Fixed::ZERO,
            opa: scale_opa(180),
        });

        // Subtle artboard corner registration ticks outside the 4 bezel corners.
        let tick_color = outline.blend_with(muted, Fixed::from_f32(0.45));
        let tick_len = Fixed::from_int(7);
        let gap = Fixed::from_int(6);
        let (x_l, x_r, y_t, y_b) = (dst.x, dst.x + dst.w, dst.y, dst.y + dst.h);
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
            paint.draw(&DrawCommand::Fill {
                area,
                transform: paint.transform(),
                quad: paint.quad(),
                color: tick_color,
                radius: Fixed::ZERO,
                opa: scale_opa(92),
            });
        }
    }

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
    if state.pixel_grid {
        let (gw, gh) = state.session.logical_size();
        let px_w = dst.w.to_f32() / f32::from(gw.max(1));
        let px_h = dst.h.to_f32() / f32::from(gh.max(1));
        if px_w >= 3.0 && px_h >= 3.0 {
            let grid_color = ink;
            for gx in 1..gw {
                let x = dst.x.to_f32() + (f32::from(gx) * px_w).round();
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(Fixed::from_f32(x), dst.y, Fixed::ONE, dst.h),
                    transform: paint.transform(),
                    quad: paint.quad(),
                    color: grid_color,
                    radius: Fixed::ZERO,
                    opa: 26,
                });
            }
            for gy in 1..gh {
                let y = dst.y.to_f32() + (f32::from(gy) * px_h).round();
                paint.draw(&DrawCommand::Fill {
                    area: Rect::new(dst.x, Fixed::from_f32(y), dst.w, Fixed::ONE),
                    transform: paint.transform(),
                    quad: paint.quad(),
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
                transform: paint.transform(),
                quad: paint.quad(),
                color: info,
                width: Fixed::ONE,
                radius: Fixed::ZERO,
                opa: 220,
            });
        }
    }
}
