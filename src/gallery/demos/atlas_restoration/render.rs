use super::geometry::board_geometry;
use super::motion::Exposure;
use super::state::{ChartSubject, PicturePrint, PictureSurface, PlotSwitch};
use super::style::{APRICOT, BG, BLUE, CELL, ERROR, GRID, MINT, TEXT};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered};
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

fn paint_board(painter: &mut PlayPainter<'_, '_>, model: &PictureModel, exposure: &Exposure) {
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
        painter.fill(Rect::new(left + offset, top - 9, 1, 2), GRID, Fixed::ZERO);
        painter.fill(Rect::new(left - 9, top + offset, 2, 1), GRID, Fixed::ZERO);
    }
    let checked = matches!(model.message(), PictureMessage::Checked(errors) if errors != 0);
    for cell in 0..size * size {
        let x = geometry.x + i32::from(cell % size) * cell_size;
        let y = geometry.y + i32::from(cell / size) * cell_size;
        let inner = cell_size - 1;
        let value = model.cell(cell);
        let mid = cell_size / 2;
        let row = usize::from(cell / size);
        let column = usize::from(cell % size);
        let ink = exposure.ink(column, row);
        let (dx, dy) = exposure.direction(column, row);
        let filled = value == PictureCell::Filled;
        if !filled || ink > 0 {
            painter.fill(Rect::new(x, y, inner, inner), CELL, Fixed::ZERO);
        }
        if filled {
            let inset = mid * ink * ink / 13500;
            let tone = if ink > 54 {
                Color::rgb(55, 109, 254)
            } else {
                BLUE
            };
            painter.fill(
                Rect::new(
                    x + inset * (1 - dx),
                    y + inset * (1 - dy),
                    inner - inset * 2,
                    inner - inset * 2,
                ),
                tone,
                Fixed::ZERO,
            );
        } else if value == PictureCell::EmptyMark {
            let lo = cell_size / 4;
            let hi = inner - lo;
            // Keep both strokes moving with the hand along the dominant axis.
            let (start, end) = if dx < 0 { (hi, lo) } else { (lo, hi) };
            let (top, bottom) = if dy < 0 { (hi, lo) } else { (lo, hi) };
            let second = if dx == 0 {
                (end, top, start, bottom, 38)
            } else {
                (start, bottom, end, top, 38)
            };
            for (from, a, to, b, delay) in [(start, top, end, bottom, 0), second] {
                let travel = (100 - ink - delay).clamp(0, 62);
                if travel > 0 {
                    painter.line(
                        Point::new(x + from, y + a),
                        Point::new(
                            x + from + (to - from) * travel / 62,
                            y + a + (b - a) * travel / 62,
                        ),
                        GRID,
                        Fixed::from_int((cell_size / 15).max(1)),
                    );
                }
            }
        } else if ink > 0 {
            // Lift the old mark away with the eraser, leaving the clue legible.
            let reach = (mid - 3) * ink / 110;
            let shift = (mid - 3 - reach) / 2;
            painter.border(
                centered(
                    Point::new(x + mid + dx * shift, y + mid + dy * shift),
                    2 + 2 * reach,
                    2 + 2 * reach,
                ),
                Color::rgba(124, 193, 255, (2 * ink) as u8),
                Fixed::ONE,
                Fixed::from_int(1 + reach),
            );
        }
        let mut flare = 0;
        for (axis, index, base) in [(0, row, x - left), (1, column, y - top)] {
            if let Some(distance) = exposure.sweep(axis, index, geometry.size) {
                let local = distance - base;
                flare = flare.max((mid - (local - mid).abs()).max(0) / 4);
                // One moving core and its trailing filament link consecutive
                // stars. Clip all spans to this cell before painting any hints.
                let backwards = exposure.reversed(axis, index);
                let trail = if filled { cell_size } else { mid };
                for (start, end, width, alpha) in [
                    (-trail, 0, 1, 91),
                    (-trail / 2, 1, 3, 69),
                    (-4, 4, 7, 64),
                    (-2, 2, 3, 234),
                    (0, 1, 9, 229),
                ] {
                    let (lo, hi) = if backwards {
                        (-end, -start)
                    } else {
                        (start, end)
                    };
                    let a = (local + lo).clamp(0, inner);
                    let b = (local + hi).clamp(0, inner);
                    if a >= b {
                        continue;
                    }
                    let stroke = if axis == 0 {
                        Rect::new(x + a, y + mid - width / 2, b - a, width)
                    } else {
                        Rect::new(x + mid - width / 2, y + a, width, b - a)
                    };
                    painter.fill(stroke, Color::rgba(151, 229, 255, alpha), Fixed::ZERO);
                }
            }
        }
        if filled {
            let resting = (cell_size / 6).max(4);
            let beat = (50 - (ink - 50).abs()) * mid / 160;
            let r = (resting + beat + flare).min(mid - 1);
            // The moving core starts at the incoming edge and overshoots
            // slightly before settling. Keep even the flare inside the tile.
            let reach = (mid - r - 1).max(0);
            let offset = (mid * ink * (ink - 38) / 8000).clamp(-reach, reach);
            let cx = x + mid - dx * offset;
            let cy = y + mid - dy * offset;
            if ink > 15 && (dx != 0 || dy != 0) {
                let tail = mid - 2;
                painter.line(
                    Point::new(x + mid - dx * tail, y + mid - dy * tail),
                    Point::new(cx, cy),
                    Color::rgba(132, 219, 255, (ink * 2) as u8),
                    Fixed::from_int(2),
                );
            }
            star(painter, cx, cy, r, TEXT);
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

fn chapter_chart(chapter: i32) -> Rect {
    Rect::new((chapter % 3) * 128, (chapter / 3) * 96, 128, 96)
}

#[crate::view(component=PlotSwitch,name="PlotSwitch",priority=61)]
pub(super) fn switch_render(
    component: component!(),
    model: model!(component.model, watch(tool)),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    tiles.key(paint, u8::from(model.tool() == component.tool));
}

#[crate::view(component=ChartSubject,name="ChartSubject",priority=61)]
pub(super) fn subject_render(
    component: component!(),
    expedition: model!(component.expedition, watch(chapter)),
    charts: res!(Backdrop),
    paint: paint!(),
) {
    let r = paint.rect();
    let transform = paint.transform();
    charts.region(
        &mut PlayPainter::new(paint, transform),
        chapter_chart(i32::from(
            component.chapter.unwrap_or_else(|| expedition.chapter()),
        )),
        r,
    );
}

/// Keep the picture the player just revealed beside the chapter illustration.
#[crate::view(component = PicturePrint, name = "PicturePrint", priority = 60)]
pub(super) fn print_render(
    model: model!(component.model, watch(modal)),
    charts: res!(Backdrop),
    paint: paint!(),
) {
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 260, 42);
    let mut p = PlayPainter::new(paint, transform);
    let size = model.level().size();
    let step = 40 / i32::from(size);
    let start = (42 - step * i32::from(size)) / 2;
    for index in 0..size * size {
        if model.cell(index) == PictureCell::Filled {
            let x = 8 + start + i32::from(index % size) * step;
            let y = start + i32::from(index / size) * step;
            p.fill(Rect::new(x, y, step - 1, step - 1), MINT, Fixed::ZERO);
        }
    }
    charts.region(
        &mut p,
        chapter_chart(i32::from(model.level_index() / 6)),
        Rect::new(204, 0, 56, 42),
    );
}

#[crate::view(component = PictureSurface, name = "PictureSurface", priority = 60)]
pub(super) fn surface_render(
    model: model!(component.model, watch(visual_revision)),
    charts: res!(Backdrop),
    exposure: res!(Exposure),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(Rect::new(0, 0, 480, 320), BG, Fixed::ZERO);
    let chapter = i32::from(model.level_index() / 6);
    charts.region(
        &mut painter,
        chapter_chart(chapter),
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
    paint_board(&mut painter, model, &exposure);
}
