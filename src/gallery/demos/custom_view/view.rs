use crate::prelude::draw::*;
use crate::prelude::*;
use crate::render::scene::{LineCap, LineJoin, Paint};
use crate::types::Transform;
use crate::ui::Theme;
use crate::ui::theme::ThemedColor;

pub(super) static DIAMOND_PATH: Path = path!(M 50 0 L 100 50 L 50 100 L 0 50 Z);

#[crate::component]
#[derive(Clone, Copy)]
pub struct Diamond {
    #[property]
    pub color: Color,
    #[property]
    pub line_width: Fixed,
}

impl Diamond {
    pub(super) fn next_color(self) -> Self {
        let index = PALETTE
            .iter()
            .position(|color| *color == self.color)
            .unwrap_or(0);
        Self {
            color: PALETTE[(index + 1) % PALETTE.len()],
            ..self
        }
    }
}

impl Default for Diamond {
    fn default() -> Self {
        Self {
            color: Color::rgb(255, 255, 255),
            line_width: Fixed::from_int(1),
        }
    }
}

#[crate::view(component = Diamond, name = "Diamond", priority = 60)]
pub fn diamond_render(component: component!(), paint: paint!()) {
    let rect = paint.rect();
    let transform = paint
        .transform()
        .compose(&Transform::translate(rect.x, rect.y))
        .compose(&Transform::scale(
            rect.w / Fixed::from_int(100),
            rect.h / Fixed::from_int(100),
        ));
    let stroke_paint = Paint::Color(component.color);
    let dash: [Fixed; 0] = [];
    paint.draw(&DrawCommand::StrokePath {
        path: &DIAMOND_PATH,
        transform,
        paint: &stroke_paint,
        width: component.line_width,
        opa: 255,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: Fixed::from_int(4),
        dash: &dash,
    });
}

/// Post-children corner reticle and badge overlay rendered via `phase = AfterChildren`.
#[crate::component]
#[derive(Clone, Copy)]
pub struct CornerReticle {
    #[property]
    pub color: ThemedColor,
    #[property]
    pub badge_color: ThemedColor,
    #[property]
    pub arm: Fixed,
}

impl Default for CornerReticle {
    fn default() -> Self {
        Self {
            color: ThemedColor::Token(ColorToken::Primary),
            badge_color: ThemedColor::Token(ColorToken::Secondary),
            arm: Fixed::from_int(10),
        }
    }
}

impl CornerReticle {
    pub fn new(color: impl Into<ThemedColor>, badge_color: impl Into<ThemedColor>) -> Self {
        Self {
            color: color.into(),
            badge_color: badge_color.into(),
            arm: Fixed::from_int(10),
        }
    }
}

#[crate::view(
    component = CornerReticle,
    name = "CornerReticle",
    priority = 80,
    phase = AfterChildren
)]
pub fn corner_reticle_render(component: component!(), theme: res!(Theme), paint: paint!()) {
    let rect = paint.rect();
    let inset = Fixed::from_int(4);
    let arm = component
        .arm
        .min((rect.w - inset * Fixed::from_int(2)) / Fixed::from_int(3))
        .min((rect.h - inset * Fixed::from_int(2)) / Fixed::from_int(3));
    if arm <= Fixed::ZERO {
        return;
    }

    let state = paint.state();
    let stroke = component.color.resolve_in(&theme, state);
    let badge = component.badge_color.resolve_in(&theme, state);
    let transform = paint.transform();
    let x0 = rect.x + inset;
    let y0 = rect.y + inset;
    let x1 = rect.x + rect.w - inset;
    let y1 = rect.y + rect.h - inset;

    let segments = [
        // Top-left bracket
        (Point::new(x0, y0), Point::new(x0 + arm, y0)),
        (Point::new(x0, y0), Point::new(x0, y0 + arm)),
        // Top-right bracket
        (Point::new(x1 - arm, y0), Point::new(x1, y0)),
        (Point::new(x1, y0), Point::new(x1, y0 + arm)),
        // Bottom-left bracket
        (Point::new(x0, y1 - arm), Point::new(x0, y1)),
        (Point::new(x0, y1), Point::new(x0 + arm, y1)),
        // Bottom-right bracket
        (Point::new(x1 - arm, y1), Point::new(x1, y1)),
        (Point::new(x1, y1 - arm), Point::new(x1, y1)),
    ];

    for (p1, p2) in segments {
        paint.draw(&DrawCommand::Line {
            p1,
            p2,
            transform,
            color: stroke,
            width: Fixed::from_int(2),
            opa: 220,
        });
    }

    // Crisp corner badge dot rendered over children in the AfterChildren pass.
    let dot_size = Fixed::from_int(6);
    let dot = Rect::new(
        x1 - dot_size - Fixed::from_int(2),
        y0 + Fixed::from_int(2),
        dot_size,
        dot_size,
    );
    paint.draw(&DrawCommand::Fill {
        area: dot,
        transform,
        quad: paint.quad_for(dot),
        color: badge,
        radius: Fixed::from_int(3),
        opa: 255,
    });
}

pub const PALETTE: [Color; 3] = [
    Color::rgb(68, 204, 188),
    Color::rgb(242, 184, 64),
    Color::rgb(238, 122, 112),
];
