use super::geometry::board_geometry;
use super::state::PictureSurface;
use super::style::{APRICOT, BG, BLUE, CELL, ERROR, GRID, MINT, TEXT};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::Backdrop;
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::picture::{PictureCell, PictureMessage, PictureModel};
use crate::prelude::{Color, Fixed, Point, Rect};

/// Orthogonal spans work on a basic framebuffer, even for the small grids.
fn star(p: &mut PlayPainter<'_, '_>, x: i32, y: i32, r: i32, color: Color) {
    for (reach, waist) in [(r, 1), (r * 2 / 3, 2), (r / 3, 3)] {
        p.fill(
            Rect::new(x - reach, y - waist, 2 * reach, 2 * waist),
            color,
            Fixed::ZERO,
        );
        p.fill(
            Rect::new(x - waist, y - reach, 2 * waist, 2 * reach),
            color,
            Fixed::ZERO,
        );
    }
}

fn reticle(p: &mut PlayPainter<'_, '_>, x: i32, y: i32, span: i32) {
    let segments = if span < 28 { 3 } else { 5 };
    for i in 0..segments {
        let a = i * span / segments;
        let length = (i + 1) * span / segments - a - 2;
        for edge in [0, span - 2] {
            p.fill(Rect::new(x + a, y + edge, length, 2), ERROR, Fixed::ZERO);
            p.fill(Rect::new(x + edge, y + a, 2, length), ERROR, Fixed::ZERO);
        }
    }
}

fn paint_board(painter: &mut PlayPainter<'_, '_>, model: &PictureModel) {
    let level = model.level();
    let size = level.size();
    let geometry = board_geometry(model);
    let cell_size = geometry.cell;
    let (left, top) = (geometry.x, geometry.y);
    // The tick marks share an origin with both the clue labels and the hit grid.
    painter.fill(
        Rect::new(left - 1, top - 1, geometry.size + 1, geometry.size + 1),
        GRID,
        Fixed::ZERO,
    );
    painter.fill(
        Rect::new(left - 7, top - 7, geometry.size + 7, 1),
        GRID,
        Fixed::ZERO,
    );
    painter.fill(
        Rect::new(left - 7, top - 7, 1, geometry.size + 7),
        GRID,
        Fixed::ZERO,
    );
    star(painter, left - 7, top - 7, 9, TEXT);
    for tick in 0..i32::from(size) {
        let offset = tick * cell_size + cell_size / 2;
        painter.fill(Rect::new(left + offset, top - 11, 1, 4), TEXT, Fixed::ZERO);
        painter.fill(Rect::new(left - 11, top + offset, 4, 1), TEXT, Fixed::ZERO);
    }
    let checked = matches!(model.message(), PictureMessage::Checked(errors) if errors != 0);
    for cell in 0..size * size {
        let x = geometry.x + i32::from(cell % size) * cell_size;
        let y = geometry.y + i32::from(cell / size) * cell_size;
        let inner = cell_size - 1;
        let value = model.cell(cell);
        let mid = cell_size / 2;
        let fill = if value == PictureCell::Filled {
            BLUE
        } else {
            CELL
        };
        painter.fill(Rect::new(x, y, inner, inner), fill, Fixed::ZERO);
        if value == PictureCell::Filled {
            star(painter, x + mid, y + mid, (cell_size / 6).max(4), TEXT);
        }
        if value == PictureCell::EmptyMark {
            let lo = cell_size / 4;
            let hi = inner - lo;
            let width = Fixed::from_int((cell_size / 16).max(1));
            painter.line(
                Point::new(x + lo, y + lo),
                Point::new(x + hi, y + hi),
                GRID,
                width,
            );
            painter.line(
                Point::new(x + hi, y + lo),
                Point::new(x + lo, y + hi),
                GRID,
                width,
            );
        }
        if level.is_given(cell) {
            painter.border(
                Rect::new(x + 2, y + 2, cell_size - 5, cell_size - 5),
                APRICOT,
                Fixed::ONE,
                Fixed::from_int(2),
            );
        }
        // After a check, the wrong cells keep a red frame until the next stroke.
        let wrong =
            (value == PictureCell::Filled) != level.target(cell) && value != PictureCell::Unknown;
        if checked && wrong {
            painter.border(
                Rect::new(x + 1, y + 1, cell_size - 3, cell_size - 3),
                ERROR,
                Fixed::from_int(2),
                Fixed::from_int(2),
            );
        }
        if model.message() == PictureMessage::Hint(cell) {
            painter.border(
                Rect::new(x - 1, y - 1, cell_size + 1, cell_size + 1),
                APRICOT,
                Fixed::from_int(2),
                Fixed::from_int(3),
            );
        }
        if model.cursor() == cell {
            reticle(painter, x, y, inner);
        }
    }
    // Every fifth line is heavier on the big boards, to help counting.
    if size >= 8 {
        let at = 5 * cell_size;
        let (left, top) = (geometry.x, geometry.y);
        let end = geometry.size + 1;
        painter.line(
            Point::new(left + at - 1, top - 2),
            Point::new(left + at - 1, top + end),
            MINT,
            Fixed::from_int(2),
        );
        painter.line(
            Point::new(left - 2, top + at - 1),
            Point::new(left + end, top + at - 1),
            MINT,
            Fixed::from_int(2),
        );
    }
}

#[crate::view(component = PictureSurface, name = "PictureSurface", priority = 60)]
pub(super) fn surface_render(
    model: model!(component.model, watch(visual_revision)),
    charts: res!(Backdrop),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(Rect::new(0, 0, 480, 320), BG, Fixed::ZERO);
    let chapter = i32::from(model.level_index() / 6);
    charts.region(
        &mut painter,
        Rect::new((chapter % 3) * 128, (chapter / 3) * 96, 128, 96),
        Rect::new(341, 44, 128, 96),
    );
    painter.fill(Rect::new(328, 5, 1, 310), GRID, Fixed::ZERO);
    painter.fill(Rect::new(338, 28, 101, 4), BLUE, Fixed::ZERO);
    for n in 0..4 {
        let x = 443 + n * 7;
        painter.line(
            Point::new(x, 32),
            Point::new(x + 4, 28),
            BLUE,
            Fixed::from_int(3),
        );
    }
    for (x, y) in [
        (6, 48),
        (14, 32),
        (28, 26),
        (41, 13),
        (29, 5),
        (7, 12),
        (310, 21),
        (317, 13),
    ] {
        painter.fill(Rect::new(x, y, 2, 2), TEXT, Fixed::ZERO);
    }
    for (a, b) in [
        ((6, 48), (14, 32)),
        ((14, 32), (28, 26)),
        ((28, 26), (41, 13)),
        ((310, 21), (317, 13)),
    ] {
        painter.line(
            Point::new(a.0, a.1),
            Point::new(b.0, b.1),
            MINT,
            Fixed::from_ratio(1, 2),
        );
    }
    paint_board(&mut painter, model);
}
