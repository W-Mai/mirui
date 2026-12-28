use super::motion::Bloom;
use super::state::{MossModalSurface, MossSurface};
use super::style::{ACTIVE, BACKGROUND, BOARD};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered};
use crate::gallery::play::moss::{GRID_HEIGHT, GRID_WIDTH, MossCells, MossModal};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::{Color, Fixed, Point, Rect};

pub(super) const CELL_ORIGIN: (i32, i32) = (10, 38);
pub(super) const CELL_PITCH: i32 = 23;
pub(super) const SEED_CARD_TOP: i32 = 88;
pub(super) const SEED_CARD_LEFT: [i32; 3] = [29, 171, 313];

fn slot(x: u8, y: u8, age: u8) -> u8 {
    let pair = match age {
        1 => 0,
        2..=4 => 2,
        5..=8 => 4,
        _ => 6,
    };
    pair + ((x ^ y ^ (y >> 1)) & 1)
}

fn lattice(p: &mut PlayPainter<'_, '_>) {
    let shade = Color::rgba(0, 26, 42, 159);
    let rim = Color::rgba(200, 245, 245, 63);
    let (left, top) = (CELL_ORIGIN.0 - 1, CELL_ORIGIN.1 - 1);
    let width = CELL_PITCH * i32::from(GRID_WIDTH);
    let height = CELL_PITCH * i32::from(GRID_HEIGHT);
    for x in 0..=i32::from(GRID_WIDTH) {
        let at = left + x * CELL_PITCH;
        if p.visible(Rect::new(at, top, 2, height)) {
            p.fill(Rect::new(at, top, 1, height), shade, Fixed::ZERO);
            p.fill(Rect::new(at + 1, top, 1, height), rim, Fixed::ZERO);
        }
    }
    for y in 0..=i32::from(GRID_HEIGHT) {
        let at = top + y * CELL_PITCH;
        if p.visible(Rect::new(left, at, width, 2)) {
            p.fill(Rect::new(left, at, width, 1), shade, Fixed::ZERO);
            p.fill(Rect::new(left, at + 1, width, 1), rim, Fixed::ZERO);
        }
    }
}

pub(super) struct Buds(pub(super) Tiles);

fn garden(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    buds: &Buds,
    cells: &MossCells,
    previous: &MossCells,
    bloom: &Bloom,
) {
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            let age = cells.get(x, y);
            let time = bloom.progress(x, y);
            if age == 0 && previous.get(x, y) == 0 && time.is_none() {
                continue;
            }
            let center = Point::new(
                CELL_ORIGIN.0 + i32::from(x) * CELL_PITCH + 11,
                CELL_ORIGIN.1 + i32::from(y) * CELL_PITCH + 11,
            );
            if !p.visible(centered(center, 26, 26)) {
                continue;
            }
            let old = previous.get(x, y);
            let tile = centered(center, 22, 22);
            let Some(t) = time else {
                if age == 0 {
                    tiles.overlay(p, 8, centered(center, 8, 8), 112);
                } else {
                    tiles.draw(p, slot(x, y, age), tile);
                }
                continue;
            };
            let heading = bloom.facing(x, y);
            if age == 0 {
                // Fold back towards the patch, then leave the one-generation
                // trace only when this was a live cell in the previous step.
                let left = 100 - t;
                let size = 8 + left * 12 / 100;
                let alpha = if old > 0 { 112 + left } else { left * 2 };
                if old > 0 && t < 46 {
                    tiles.overlay(p, slot(x, y, old), tile, ((46 - t) * 255 / 46) as u8);
                }
                let fade = if old > 0 { t.min(46) } else { 46 };
                tiles.overlay(
                    p,
                    8,
                    centered(center, size, size),
                    (alpha * fade / 46) as u8,
                );
                if t < 86 {
                    let frame = (left / 17) as u8;
                    buds.0
                        .overlay(p, frame * 8 + heading, tile, (left * 2) as u8);
                }
            } else if age > 1 && old != 0 {
                tiles.draw(p, slot(x, y, old), tile);
                tiles.overlay(p, slot(x, y, age), tile, (t * 255 / 100) as u8);
            } else {
                // Seed coat, stem, opening leaves, then five petals. A small
                // fleck of dew travels up from the new blossom.
                let size = 22 - (72 - t).max(0).pow(2) * 16 / 5184;
                let alpha = (t * t * 255 / 8500).min(255) as u8;
                tiles.overlay(p, slot(x, y, age), centered(center, size, size), alpha);
                let frame = (t * 12 / 92).min(11) as u8;
                let opacity = ((100 - t) * 8).min(255) as u8;
                buds.0.overlay(p, frame * 8 + heading, tile, opacity);
                if (40..93).contains(&t) {
                    let drift = [2, 4, 6, 5, -2, -5, -6, -4][heading as usize];
                    let x = center.x.to_int() + drift * (t - 10) / 68;
                    let y = center.y.to_int() - 2 - (t - 40) / 7;
                    let dew = Color::rgba(252, 255, 241, (230 - 8 * (65 - t).abs()) as u8);
                    p.fill(Rect::new(x - 2, y, 5, 1), dew, Fixed::ZERO);
                    p.fill(Rect::new(x, y - 2, 1, 5), dew, Fixed::ZERO);
                }
            }
        }
    }
}

#[crate::view(component=MossSurface,name="MossSurface",priority=60)]
pub(super) fn surface_render(
    model: model!(component.model, watch(visual_revision)),
    rain: res!(Backdrop),
    tiles: res!(Tiles),
    bloom: res!(Bloom),
    buds: res!(Buds),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut p = PlayPainter::new(paint, transform);
    rain.draw(&mut p, Rect::new(0, 0, 480, 320));
    lattice(&mut p);
    garden(
        &mut p,
        &tiles,
        &buds,
        model.cells(),
        model.previous(),
        &bloom,
    );
}

/// The panel a dialog sits on: the seeds need more room than a question.
pub(super) fn modal_frame(modal: MossModal) -> Rect {
    if modal == MossModal::Seeds {
        Rect::new(17, 40, 446, 258)
    } else {
        Rect::new(17, 65, 446, 206)
    }
}

fn paint_seed_preview(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    cells: &MossCells,
    origin_x: i32,
    origin_y: i32,
) {
    for y in 0..GRID_HEIGHT {
        for x in 0..GRID_WIDTH {
            if cells.get(x, y) != 0 {
                tiles.draw(
                    painter,
                    slot(x, y, 1),
                    Rect::new(
                        origin_x + i32::from(x) * 6,
                        origin_y + i32::from(y) * 6,
                        6,
                        6,
                    ),
                );
            }
        }
    }
}

#[crate::view(
    component = MossModalSurface,
    name = "MossModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    model: model!(component.model, watch(modal, seed_id)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    if model.modal() == MossModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(1, 24, 45, 174),
        Fixed::ZERO,
    );
    let frame = modal_frame(model.modal());
    painter.fill(frame, BACKGROUND, Fixed::from_int(10));
    painter.border(
        frame,
        Color::rgb(72, 96, 67),
        Fixed::ONE,
        Fixed::from_int(10),
    );
    if model.modal() == MossModal::Seeds {
        for (seed_id, left) in SEED_CARD_LEFT.into_iter().enumerate() {
            let card = Rect::new(left, SEED_CARD_TOP, 135, 96);
            painter.fill(card, BOARD, Fixed::from_int(7));
            painter.border(
                card,
                if usize::from(model.seed_id()) == seed_id {
                    ACTIVE
                } else {
                    Color::rgb(72, 96, 67)
                },
                Fixed::ONE,
                Fixed::from_int(7),
            );
            let cells = MossCells::seed(seed_id as u8).expect("built-in seed");
            paint_seed_preview(&mut painter, &tiles, &cells, left + 8, SEED_CARD_TOP + 12);
        }
    } else {
        tiles.draw(&mut painter, 4, Rect::new(60, 124, 75, 75));
    }
}
