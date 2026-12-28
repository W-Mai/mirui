use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Tiles, centered};
use crate::gallery::play::lumen::{LumenModel, MAX_STARS};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::*;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StarRow {
    /// What a solve would give now, small in the side panel.
    Live,
    /// The stars of a solve, landing one by one on the result card.
    Result,
}

impl StarRow {
    /// The row's own size and the radius of its stars.
    const fn geometry(self) -> (i32, i32, i32) {
        match self {
            Self::Live => (66, 18, 9),
            Self::Result => (150, 40, 16),
        }
    }
}

#[crate::component]
pub(super) struct LumenStars {
    pub(super) model: model!(LumenModel),
    pub(super) row: StarRow,
}

#[crate::view(component = LumenStars, name = "LumenStars", priority = 60)]
pub(super) fn stars_render(
    component: component!(),
    model: model!(component.model, watch(visual_revision)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    let (width, height, radius) = component.row.geometry();
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), width, height);
    let mut painter = PlayPainter::new(paint, transform);
    let spacing = width / i32::from(MAX_STARS);
    let shown = if model.solved() {
        model.earned()
    } else {
        model.live_rating()
    };
    for star in 0..i32::from(MAX_STARS) {
        let center = Point::new(spacing / 2 + star * spacing, height / 2);
        let radius = Fixed::from_int(radius);
        let size = radius.to_int() * 2;
        tiles.draw(&mut painter, 8, centered(center, size, size));
        let scale = match component.row {
            StarRow::Live if star < i32::from(shown) => Fixed::ONE,
            StarRow::Live => Fixed::ZERO,
            StarRow::Result => model.motion().star(star as usize),
        };
        if scale > Fixed::ZERO {
            let shown = ((radius * scale) * 2).to_int().max(1);
            tiles.draw(&mut painter, 7, centered(center, shown, shown));
        }
    }
}

#[crate::component]
pub(super) struct PuzzleKey {
    pub(super) model: model!(LumenModel),
    pub(super) level: usize,
}

#[crate::view(component = PuzzleKey, name = "LumenPuzzle", priority = 61)]
pub(super) fn puzzle_render(
    component: component!(),
    model: model!(component.model, watch(level_index)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    tiles.key(
        paint,
        if model.level_index() == component.level {
            11
        } else {
            3
        },
    );
}
