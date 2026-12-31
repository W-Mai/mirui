//! Custom leaf views built with public safe [`View::with_intrinsic_size`] and [`IntrinsicSizeCtx`].
//!
//! Zero `World` access, zero `unsafe`, zero steady-state heap allocations.

use alloc::borrow::Cow;

use crate::prelude::draw::*;
use crate::prelude::*;
use crate::render::raster::FillRule;
use crate::render::scene::{LineCap, LineJoin, Paint};
use crate::types::Transform;
use crate::ui::View;

static SPECULAR_ARC: Path = path!(M 16 26 Q 50 4 84 26 L 78 36 Q 50 18 22 36 Z);
static INNER_DIAMOND: Path = path!(M 50 22 L 74 50 L 50 78 L 26 50 Z);

/// Compact dual-swatch pill badge whose intrinsic dimensions come purely from
/// safe [`View::with_intrinsic_size`] + [`IntrinsicSizeCtx`] font metrics.
#[crate::component]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MaterialBadge {
    #[property]
    pub base_color: Color,
    #[property]
    pub accent_color: Color,
    #[property(layout)]
    pub label: Cow<'static, str>,
}

impl Default for MaterialBadge {
    fn default() -> Self {
        Self {
            base_color: Color::rgb(68, 128, 245),
            accent_color: Color::rgb(255, 198, 92),
            label: Cow::Borrowed("Material"),
        }
    }
}

fn measure_badge(badge: &MaterialBadge, ctx: &IntrinsicSizeCtx<'_>) -> Option<(Fixed, Fixed)> {
    let lh = ctx.line_height().max(Fixed::from_int(14));
    let swatch_w = lh + Fixed::from_int(8);
    let label_w = ctx.measure_text(&badge.label).min(Fixed::from_int(96));
    let width = (swatch_w + label_w / Fixed::from_int(4) + Fixed::from_int(16))
        .clamp(Fixed::from_int(46), Fixed::from_int(76));
    let height = (lh + Fixed::from_int(8)).max(Fixed::from_int(22));
    Some((width, height))
}

#[crate::view(component = MaterialBadge, name = "MaterialBadge", priority = 60)]
fn material_badge_render(badge: component!(), theme: res!(Theme), paint: paint!()) {
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }
    let radius = rect.h / Fixed::from_int(2);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: theme.resolve(ColorToken::Surface),
        radius,
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: theme.resolve(ColorToken::Outline),
        width: Fixed::ONE,
        radius,
        opa: 180,
    });

    let pad = Fixed::from_int(4);
    let dot_d = (rect.h - pad * Fixed::from_int(2)).max(Fixed::from_int(8));
    let base_dot = Rect::new(rect.x + pad, rect.y + pad, dot_d, dot_d);
    let base_radius = dot_d / Fixed::from_int(2);
    paint.draw(&DrawCommand::Fill {
        area: base_dot,
        transform: paint.transform(),
        quad: paint.quad_for(base_dot),
        color: badge.base_color,
        radius: base_radius,
        opa: 255,
    });
    let accent_x = base_dot.x + dot_d * Fixed::from_ratio(2, 3);
    let accent_dot = Rect::new(accent_x, rect.y + pad, dot_d, dot_d);
    paint.draw(&DrawCommand::Fill {
        area: accent_dot,
        transform: paint.transform(),
        quad: paint.quad_for(accent_dot),
        color: badge.accent_color,
        radius: base_radius,
        opa: 255,
    });
    paint.draw(&DrawCommand::Border {
        area: accent_dot,
        transform: paint.transform(),
        quad: paint.quad_for(accent_dot),
        color: theme.resolve(ColorToken::Surface),
        width: Fixed::ONE,
        radius: base_radius,
        opa: 255,
    });

    // Subtle specular bar representing live material activity.
    let bar_x = accent_dot.x + dot_d + Fixed::from_int(5);
    let bar_w = (rect.x + rect.w - bar_x - Fixed::from_int(6)).max(Fixed::ZERO);
    if bar_w >= Fixed::from_int(6) {
        let bar_h = Fixed::from_int(4);
        let bar = Rect::new(
            bar_x,
            rect.y + (rect.h - bar_h) / Fixed::from_int(2),
            bar_w,
            bar_h,
        );
        paint.draw(&DrawCommand::Fill {
            area: bar,
            transform: paint.transform(),
            quad: paint.quad_for(bar),
            color: badge.base_color,
            radius: Fixed::from_int(2),
            opa: 180,
        });
    }
}

pub(super) fn badge_view() -> View {
    material_badge_render::view().with_intrinsic_size(measure_badge, true)
}

/// Interactive procedural material specimen stage driven live by inspector properties.
#[crate::component]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MaterialStage {
    #[property]
    pub base_color: Color,
    #[property]
    pub accent_color: Color,
    #[property]
    pub blend_index: usize,
    #[property]
    pub scale: Fixed,
    #[property]
    pub radius: Fixed,
    #[property]
    pub stroke_width: Fixed,
    #[property]
    pub show_grid: bool,
}

impl Default for MaterialStage {
    fn default() -> Self {
        Self {
            base_color: Color::rgba(68, 128, 245, 224),
            accent_color: Color::rgba(255, 198, 92, 255),
            blend_index: 2,
            scale: Fixed::ONE,
            radius: Fixed::from_int(20),
            stroke_width: Fixed::from_int(2),
            show_grid: true,
        }
    }
}

fn mix_blend_color(base: Color, accent: Color, blend_index: usize) -> Color {
    let channel = |b: u8, a: u8| -> u8 {
        let bf = u16::from(b);
        let af = u16::from(a);
        match blend_index {
            // Multiply
            1 => ((bf * af) / 255) as u8,
            // Screen
            2 => (255 - ((255 - bf) * (255 - af)) / 255) as u8,
            // Overlay
            3 => {
                if bf < 128 {
                    ((2 * bf * af) / 255).min(255) as u8
                } else {
                    (255 - (2 * (255 - bf) * (255 - af)) / 255) as u8
                }
            }
            // Soft Light
            4 => (((bf * 2 + af) / 3).min(255)) as u8,
            // Normal
            _ => a,
        }
    };
    Color::rgba(
        channel(base.r, accent.r),
        channel(base.g, accent.g),
        channel(base.b, accent.b),
        255,
    )
}

#[crate::view(component = MaterialStage, name = "MaterialStage", priority = 60)]
fn material_stage_render(stage: component!(), theme: res!(Theme), paint: paint!()) {
    let rect = paint.rect();
    if rect.w <= Fixed::ZERO || rect.h <= Fixed::ZERO {
        return;
    }

    let bg = theme.resolve(ColorToken::SurfaceVariant);
    let outline = theme.resolve(ColorToken::Outline);
    let outer_radius = Fixed::from_int(10);
    paint.draw(&DrawCommand::Fill {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: bg,
        radius: outer_radius,
        opa: 255,
    });

    // Optional checkerboard backdrop so alpha changes in ColorPicker are immediately visible.
    if stage.show_grid {
        let is_dark = theme.color_scheme() == ColorScheme::Dark;
        let cell_color = if is_dark {
            Color::rgba(255, 255, 255, 22)
        } else {
            Color::rgba(0, 0, 0, 20)
        };
        let step = 16_i32;
        let inset = Fixed::from_int(6);
        let grid_clip = Rect::new(
            rect.x + inset,
            rect.y + inset,
            (rect.w - inset * Fixed::from_int(2)).max(Fixed::ZERO),
            (rect.h - inset * Fixed::from_int(2)).max(Fixed::ZERO),
        );
        let max_cols = ((grid_clip.w.to_int() + step - 1) / step).clamp(0, 48);
        let max_rows = ((grid_clip.h.to_int() + step - 1) / step).clamp(0, 32);
        for row in 0..max_rows {
            for col in 0..max_cols {
                if (row + col) % 2 != 0 {
                    continue;
                }
                let cell = Rect::new(
                    grid_clip.x + Fixed::from_int(col * step),
                    grid_clip.y + Fixed::from_int(row * step),
                    Fixed::from_int(step),
                    Fixed::from_int(step),
                );
                if let Some(clipped) = cell.intersect(&grid_clip) {
                    paint.draw_clipped(
                        &DrawCommand::Fill {
                            area: clipped,
                            transform: paint.transform(),
                            quad: paint.quad_for(clipped),
                            color: cell_color,
                            radius: Fixed::ZERO,
                            opa: 255,
                        },
                        grid_clip,
                    );
                }
            }
        }
    }

    // Scaled specimen card centered inside the stage.
    let min_side = rect.w.min(rect.h);
    let scale_clamped = stage.scale.clamp(Fixed::from_f32(0.4), Fixed::from_int(2));
    let card_w = (min_side * Fixed::from_f32(0.56) * scale_clamped).clamp(
        Fixed::from_int(44),
        (rect.w - Fixed::from_int(20)).max(Fixed::from_int(44)),
    );
    let card_h = (min_side * Fixed::from_f32(0.50) * scale_clamped).clamp(
        Fixed::from_int(38),
        (rect.h - Fixed::from_int(20)).max(Fixed::from_int(38)),
    );
    let card = Rect::new(
        rect.x + (rect.w - card_w) / Fixed::from_int(2),
        rect.y + (rect.h - card_h) / Fixed::from_int(2),
        card_w,
        card_h,
    );
    let card_radius = stage
        .radius
        .clamp(Fixed::ZERO, Fixed::from_int(44))
        .min(card.w / Fixed::from_int(2))
        .min(card.h / Fixed::from_int(2));
    let stroke_w = stage.stroke_width.clamp(Fixed::ZERO, Fixed::from_int(8));

    // Soft drop shadow behind specimen.
    let shadow = Rect::new(
        card.x + Fixed::from_int(4),
        card.y + Fixed::from_int(7),
        card.w,
        card.h,
    );
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: shadow,
            transform: paint.transform(),
            quad: paint.quad_for(shadow),
            color: Color::rgba(0, 0, 0, 72),
            radius: card_radius,
            opa: 255,
        },
        rect,
    );

    // Base translucent material fill.
    paint.draw_clipped(
        &DrawCommand::Fill {
            area: card,
            transform: paint.transform(),
            quad: paint.quad_for(card),
            color: stage.base_color,
            radius: card_radius,
            opa: 255,
        },
        rect,
    );

    // Blend-mode modulated vector emblem & specular highlight inside the card.
    let blended = mix_blend_color(stage.base_color, stage.accent_color, stage.blend_index);
    let emblem_tf = paint
        .transform()
        .compose(&Transform::translate(card.x, card.y))
        .compose(&Transform::scale(
            card.w / Fixed::from_int(100),
            card.h / Fixed::from_int(100),
        ));
    let spec_paint = Paint::Color(Color::rgba(255, 255, 255, 76));
    paint.draw_clipped(
        &DrawCommand::FillPath {
            path: &SPECULAR_ARC,
            transform: emblem_tf,
            paint: &spec_paint,
            fill_rule: FillRule::NonZero,
            opa: 255,
        },
        card,
    );
    let gem_paint = Paint::Color(blended);
    paint.draw_clipped(
        &DrawCommand::FillPath {
            path: &INNER_DIAMOND,
            transform: emblem_tf,
            paint: &gem_paint,
            fill_rule: FillRule::NonZero,
            opa: 215,
        },
        card,
    );
    let rim_paint = Paint::Color(stage.accent_color);
    let dash: [Fixed; 0] = [];
    paint.draw_clipped(
        &DrawCommand::StrokePath {
            path: &INNER_DIAMOND,
            transform: emblem_tf,
            paint: &rim_paint,
            width: Fixed::from_int(2),
            opa: 240,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: Fixed::from_int(4),
            dash: &dash,
        },
        card,
    );

    // Accent border around specimen.
    if stroke_w > Fixed::ZERO {
        paint.draw_clipped(
            &DrawCommand::Border {
                area: card,
                transform: paint.transform(),
                quad: paint.quad_for(card),
                color: stage.accent_color,
                width: stroke_w,
                radius: card_radius,
                opa: 230,
            },
            rect,
        );
    }

    paint.draw(&DrawCommand::Border {
        area: rect,
        transform: paint.transform(),
        quad: paint.quad_for(rect),
        color: outline,
        width: Fixed::ONE,
        radius: outer_radius,
        opa: 180,
    });
}

pub(super) fn stage_view() -> View {
    material_stage_render::view()
}
