use super::state::{EchoModalSurface, EchoSurface};
use super::style::{ACCENT, BACKGROUND, ECHO_COLORS, HEADER, LINE, MUTED, PANEL, ROSE, TEAL, WALL};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered};
use crate::gallery::play::echo::{
    BEAT_LIMIT, BOARD_WIDTH, Direction, EchoModal, EchoModel, EchoRoom, MAX_GHOSTS,
};
use crate::gallery::play::paint::PlayPainter;
use crate::prelude::{Color, Fixed, Point, Rect};
use crate::types::Transform;

/// Leave the replay buttons on the right clear even in the widest room.
const REGION: Rect = Rect {
    x: Fixed::from_int(4),
    y: Fixed::from_int(28),
    w: Fixed::from_int(394),
    h: Fixed::from_int(248),
};
/// Thickness of the room's outer wall around the floor cells.
const FRAME: i32 = 4;
/// The beat strip under the room.
const TIMELINE_LEFT: i32 = 52;
const TIMELINE_WIDTH: i32 = 192;
const TIMELINE_TOP: i32 = 297;

/// Where the room's cells are drawn: the columns and rows they cover, the
/// cell size and the top-left corner of the first cell.
#[derive(Clone, Copy)]
pub(super) struct MapBox {
    pub(super) min_x: usize,
    pub(super) max_x: usize,
    pub(super) min_y: usize,
    pub(super) max_y: usize,
    pub(super) size: i32,
    pub(super) x: i32,
    pub(super) y: i32,
}

impl MapBox {
    const fn columns(self) -> i32 {
        (self.max_x - self.min_x + 1) as i32
    }

    const fn rows(self) -> i32 {
        (self.max_y - self.min_y + 1) as i32
    }

    pub(super) const fn contains(self, x: usize, y: usize) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }

    fn frame(self) -> Rect {
        Rect::new(
            self.x - FRAME,
            self.y - FRAME,
            self.columns() * self.size + 2 * FRAME,
            self.rows() * self.size + 2 * FRAME,
        )
    }
}

pub(super) fn map_box_from_span(span: (usize, usize, usize, usize)) -> MapBox {
    let (min_x, max_x, min_y, max_y) = span;
    let columns = (max_x - min_x + 1) as i32;
    let rows = (max_y - min_y + 1) as i32;
    let region_w = REGION.w.to_int();
    let region_h = REGION.h.to_int();
    let size = ((region_w - 2 * FRAME) / columns).min((region_h - 2 * FRAME) / rows);
    MapBox {
        min_x,
        max_x,
        min_y,
        max_y,
        size,
        x: ((480 - columns * size) / 2).min(REGION.x.to_int() + region_w - FRAME - columns * size),
        y: REGION.y.to_int() + (region_h - rows * size) / 2,
    }
}

pub(super) fn map_box(model: &EchoModel) -> MapBox {
    map_box_from_span(model.room_span())
}

pub(super) fn cell_origin(cell: u8, map: MapBox) -> (i32, i32) {
    let x = usize::from(cell) % BOARD_WIDTH;
    let y = usize::from(cell) / BOARD_WIDTH;
    (
        map.x + (x as i32 - map.min_x as i32) * map.size,
        map.y + (y as i32 - map.min_y as i32) * map.size,
    )
}

fn cell_center(cell: u8, map: MapBox) -> Point {
    let (left, top) = cell_origin(cell, map);
    Point::new(left + map.size / 2, top + map.size / 2)
}

/// The point `progress` of the way from `from` to `to`.
fn between(from: Point, to: Point, progress: Fixed) -> Point {
    Point {
        x: from.x + (to.x - from.x) * progress,
        y: from.y + (to.y - from.y) * progress,
    }
}

/// The point on a route at a fractional beat.
fn route_point(map: MapBox, beat: Fixed, cell_at: impl Fn(u8) -> u8) -> Point {
    let whole = beat.to_int().max(0) as u8;
    let fraction = beat - Fixed::from_int(i32::from(whole));
    between(
        cell_center(cell_at(whole), map),
        cell_center(cell_at(whole.saturating_add(1)), map),
        fraction,
    )
}

fn ratio(size: i32, numerator: i32, denominator: i32) -> Fixed {
    Fixed::from_int(size * numerator) / Fixed::from_int(denominator)
}

const WALKER: u8 = 0;
const FLOOR: u8 = 4;
const STONE: u8 = 5;
const BLOSSOM: u8 = 6;
const PLATE: u8 = 7;
const CLOSED: u8 = 8;
const OPEN: u8 = 9;
const CRYSTAL: u8 = 10;
const LIT: u8 = 11;
const CLOCK: u8 = 12;
const MOON: u8 = 13;

fn threshold(p: &mut PlayPainter<'_, '_>, cell: Rect, gate: usize, on: bool) {
    let tint = ECHO_COLORS[gate];
    let n = gate as i32 + 1;
    if on {
        p.border(cell, tint, Fixed::from_int(2), Fixed::from_int(3));
    }
    // The same number and colour mark each matching door and pad.
    for i in 0..n {
        let x = cell.x + cell.w / 2 + Fixed::from_int(i * 5 - n * 5 / 2);
        p.fill(
            Rect::new(x, cell.y + cell.h - Fixed::from_int(5), 3, 3),
            tint,
            Fixed::ONE,
        );
    }
}

fn paint_cell(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    model: &EchoModel,
    room: &EchoRoom,
    cell: u8,
    map: MapBox,
) {
    let s = map.size;
    let (x, y) = cell_origin(cell, map);
    let area = Rect::new(x, y, s, s);
    if !p.visible(area) {
        return;
    }
    if room.is_wall(usize::from(cell)) {
        tiles.draw(p, if cell % 3 == 0 { BLOSSOM } else { STONE }, area);
        return;
    }
    let center = cell_center(cell, map);
    let beat = model.tick();
    tiles.draw(p, FLOOR, area);
    if let Some(door) = room.door_at(cell) {
        let on = model.door_open(door, beat, model.position());
        tiles.draw(p, if on { OPEN } else { CLOSED }, area);
        threshold(p, area, door, on);
    }
    if let Some(plate) = room.plate_at(cell) {
        let on = model.door_open(plate, beat, model.position());
        tiles.draw(
            p,
            if on { LIT } else { PLATE },
            centered(center, s - 4, s - 4),
        );
        threshold(p, area, plate, on);
    }
    if cell == room.start {
        tiles.overlay(p, MOON, centered(center, s / 3, s / 3), 145);
    }
    if cell == room.end {
        let ready = model.collected_count() == model.gem_count();
        tiles.overlay(p, OPEN, area, if ready { 255 } else { 142 });
        if ready {
            p.border(area, ACCENT, Fixed::from_int(2), Fixed::from_int(5));
        } else {
            tiles.draw(p, MOON, centered(center, s / 3, s / 3));
        }
    }
    if let Some(gem) = room.gem_at(cell)
        && !model.collected(gem)
    {
        p.fill(
            centered(center, s * 2 / 3, s * 2 / 3),
            ROSE.scale_alpha(44),
            Fixed::from_int(s / 3),
        );
        tiles.draw(p, CRYSTAL, centered(center, s / 3, s * 3 / 5));
    }
    if room.clock_at(cell).is_some() {
        let ready = model.clock_open(cell, beat + 1);
        let dial = centered(center, s * 3 / 4, s * 3 / 4);
        p.fill(
            dial.inflate(Fixed::from_int(2)),
            if ready { TEAL } else { ROSE },
            Fixed::from_int(s / 2),
        );
        tiles.draw(p, CLOCK, dial);
    }
}

const COLOR_STEPS: [Color; 3] = [
    Color::rgb(184, 255, 255),
    Color::rgb(245, 217, 255),
    Color::rgb(255, 223, 236),
];
fn paint_echoes(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles, model: &EchoModel, map: MapBox) {
    let s = map.size;
    let (_, slide_tick, slide) = model.slide();
    let now = Fixed::from_int(i32::from(slide_tick));
    let travelled = now + (Fixed::from_int(i32::from(model.tick())) - now) * slide;
    let soloed = model.peek_ghost().map(usize::from);
    for (ghost, color) in ECHO_COLORS
        .iter()
        .copied()
        .enumerate()
        .take(usize::from(model.ghost_count()))
    {
        if soloed.is_some_and(|peek| peek != ghost) {
            continue;
        }
        let len = model.ghost_route_len(ghost);
        for beat in 1..=len {
            let start = cell_center(model.route_cell(ghost + 1, beat - 1), map);
            let end = cell_center(model.route_cell(ghost + 1, beat), map);
            for i in 0..3 {
                let phase = Fixed::from_ratio(i * 2 + 1, 6);
                let walked = Fixed::from_int(i32::from(beat) - 1) + phase <= travelled;
                let mut step = between(start, end, phase);
                let side = Fixed::from_int(if i % 2 == 0 { 2 } else { -2 });
                if start.x == end.x {
                    step.x += side;
                } else {
                    step.y += side;
                }
                let tint = if walked {
                    COLOR_STEPS[ghost]
                } else {
                    color.scale_alpha(if soloed.is_some() { 169 } else { 90 })
                };
                painter.fill(
                    centered(step, if walked { 5 } else { 3 }, 3),
                    tint,
                    Fixed::ONE,
                );
            }
        }
        if let Some(point) = replay_at(model, map) {
            // A soloed tape walks its route again on the board, in a loop.
            tiles.overlay(
                painter,
                ghost as u8 + 1,
                centered(point, s * 5 / 8, s * 3 / 4),
                202,
            );
        }
        let center = echo_at(model, map, ghost);
        let sprite = centered(center, s * 2 / 3, s * 4 / 5);
        tiles.overlay(
            painter,
            ghost as u8 + 1,
            sprite,
            if soloed.is_some() { 137 } else { 235 },
        );
    }
}

pub(super) fn walker_at(model: &EchoModel, map: MapBox) -> Point {
    let s = map.size;
    if let Some((progress, len, _)) = model.rewinding() {
        let beat = Fixed::from_int(i32::from(len)) * (Fixed::ONE - progress);
        route_point(map, beat, |beat| model.rewind_cell(beat.min(len)))
    } else {
        let (from, _, slide) = model.slide();
        let mut center = between(
            cell_center(from, map),
            cell_center(model.position(), map),
            slide,
        );
        let (direction, lean) = model.nudge();
        let (dx, dy) = match direction {
            Direction::Up => (0, -1),
            Direction::Right => (1, 0),
            Direction::Down => (0, 1),
            Direction::Left => (-1, 0),
            Direction::Wait => (0, 0),
        };
        let reach = lean * ratio(s, 1, 6);
        center.x += reach * Fixed::from_int(dx);
        center.y += reach * Fixed::from_int(dy);
        // Half a stride raises the walker; a held beat stays planted.
        if from != model.position() {
            center.y -= slide * (Fixed::ONE - slide) * ratio(s, 1, 4);
        }
        center
    }
}

pub(super) fn echo_at(model: &EchoModel, map: MapBox, ghost: usize) -> Point {
    let (_, tick, slide) = model.slide();
    between(
        cell_center(model.ghost_position(ghost, tick), map),
        cell_center(model.ghost_position(ghost, model.tick()), map),
        slide,
    )
}
pub(super) fn replay_at(model: &EchoModel, map: MapBox) -> Option<Point> {
    let ghost = usize::from(model.peek_ghost()?);
    let beat = model.replay_beat()?;
    Some(route_point(map, beat, |beat| {
        model.ghost_position(ghost, beat)
    }))
}

fn paint_walker(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles, model: &EchoModel, map: MapBox) {
    let s = map.size;
    if let Some((_, len, echo)) = model.rewinding() {
        let color = echo.map_or(MUTED, |echo| ECHO_COLORS[usize::from(echo)]);
        for step in 1..=len {
            painter.line(
                cell_center(model.rewind_cell(step - 1), map),
                cell_center(model.rewind_cell(step), map),
                color.scale_alpha(200),
                Fixed::from_int(2),
            );
        }
    }
    let center = walker_at(model, map);
    painter.fill(
        centered(
            Point::new(center.x, center.y + ratio(s, 3, 8)),
            s / 2,
            s / 7,
        ),
        Color::rgba(10, 15, 43, 145),
        Fixed::from_int(4),
    );
    tiles.draw(painter, WALKER, centered(center, s * 3 / 4, s * 11 / 12));
}

fn paint_timeline(painter: &mut PlayPainter<'_, '_>, model: &EchoModel) {
    let x = |beat: i32| TIMELINE_LEFT + beat * TIMELINE_WIDTH / i32::from(BEAT_LIMIT);
    for beat in 0..i32::from(BEAT_LIMIT) {
        let color = if beat < i32::from(model.tick()) {
            ACCENT
        } else {
            Color::rgb(70, 88, 144)
        };
        painter.fill(Rect::new(x(beat), TIMELINE_TOP, 3, 10), color, Fixed::ONE);
    }
    // Each echo stops on the beat its route ends and holds that cell.
    for (ghost, length) in model
        .ghost_route_lengths()
        .into_iter()
        .take(usize::from(model.ghost_count()))
        .enumerate()
        .take(MAX_GHOSTS)
    {
        let beat = i32::from(length.max(1)) - 1;
        painter.fill(
            Rect::new(x(beat), TIMELINE_TOP - 4, 3, 3),
            ECHO_COLORS[ghost],
            Fixed::ZERO,
        );
    }
}

fn paint_surface(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles, model: &EchoModel) {
    let map = map_box(model);
    let intro = model.intro();
    let mut board = painter.transformed(Transform::translate(
        Fixed::ZERO,
        (Fixed::ONE - intro) * Fixed::from_int(5),
    ));
    let frame = map.frame();
    let mut shadow = frame;
    shadow.y += Fixed::from_int(5);
    board.fill(shadow, BACKGROUND.scale_alpha(140), Fixed::from_int(7));
    board.fill(frame, WALL, Fixed::from_int(4));
    board.border(frame, LINE, Fixed::ONE, Fixed::from_int(4));
    let room = model.room();
    for y in map.min_y..=map.max_y {
        for x in map.min_x..=map.max_x {
            paint_cell(
                &mut board,
                tiles,
                model,
                room,
                (y * BOARD_WIDTH + x) as u8,
                map,
            );
        }
    }
    // The flowers overhang the masonry, away from the walkable grid.
    for x in [map.x - 16, map.x + map.size * map.columns() - 5] {
        for y in [map.y - 4, map.y + map.size * map.rows() - 19] {
            tiles.draw(&mut board, BLOSSOM, Rect::new(x, y, 21, 22));
        }
    }
    paint_echoes(&mut board, tiles, model, map);
    paint_walker(&mut board, tiles, model, map);
    if intro < Fixed::ONE {
        // The room fades in over the background as it settles.
        let veil = (Fixed::ONE - intro) * Fixed::from_int(42);
        board.fill(
            map.frame(),
            BACKGROUND.scale_alpha(veil.to_int().clamp(0, 255) as u8),
            Fixed::from_int(6),
        );
    }
    painter.fill(Rect::new(0, 0, 480, 28), HEADER, Fixed::ZERO);
    painter.fill(Rect::new(0, 272, 480, 48), HEADER, Fixed::ZERO);
    painter.fill(Rect::new(0, 27, 480, 1), LINE, Fixed::ZERO);
    painter.fill(Rect::new(0, 272, 480, 1), LINE, Fixed::ZERO);
    tiles.draw(painter, MOON, Rect::new(7, 5, 18, 18));
    tiles.draw(painter, CRYSTAL, Rect::new(218, 5, 10, 18));
    paint_timeline(painter, model);
}

#[crate::view(component = EchoSurface, name = "EchoSurface", priority = 60)]
pub(super) fn surface_render(
    model: model!(
        component.model,
        watch(level, tick, ghost_count, peek_ghost, collected_count)
    ),
    sky: res!(Backdrop),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    sky.draw(&mut painter, Rect::new(0, 0, 480, 320));
    paint_surface(&mut painter, &tiles, model);
}

/// The panel every dialog sits on.
const PANEL_RECT: Rect = Rect {
    x: Fixed::from_int(36),
    y: Fixed::from_int(40),
    w: Fixed::from_int(408),
    h: Fixed::from_int(256),
};
/// Left edges of the five legend icons in the rules.
pub(super) const LEGEND_X: [i32; 5] = [56, 134, 212, 290, 368];
const LEGEND_Y: i32 = 98;

fn paint_legend(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles) {
    for (x, slot) in LEGEND_X
        .into_iter()
        .zip([PLATE, CLOSED, CLOCK, CRYSTAL, OPEN])
    {
        let width = if slot == CRYSTAL { 13 } else { 24 };
        tiles.draw(
            painter,
            slot,
            centered(Point::new(x + 28, LEGEND_Y), width, 24),
        );
    }
}

/// A room lights its arch when the walker returns with every fragment.
/// The final panorama shows all twelve gates open.
fn paint_progress(p: &mut PlayPainter<'_, '_>, sky: &Backdrop, tiles: &Tiles, solved: u8) {
    let scene = Rect::new(52, 157, 376, 74);
    sky.region(p, Rect::new(24, 38, 376, 74), scene);
    p.fill(scene, BACKGROUND.scale_alpha(92), Fixed::ZERO);
    for room in 0..12_i32 {
        let x = 54 + room * 31;
        let open = room < i32::from(solved);
        let current = room + 1 == i32::from(solved);
        let floor = Rect::new(x, 214, 31, 15);
        tiles.draw(p, if room % 4 == 0 { BLOSSOM } else { STONE }, floor);
        let arch = Rect::new(x + 1, 179, 29, 36);
        if open {
            p.fill(arch, ACCENT.scale_alpha(82), Fixed::from_int(12));
            tiles.draw(p, OPEN, arch);
            tiles.draw(p, CRYSTAL, Rect::new(x + 11, 163, 9, 14));
            if current {
                tiles.draw(p, WALKER, Rect::new(x + 3, 186, 25, 30));
            }
        } else {
            tiles.overlay(p, CLOSED, arch, 210);
        }
    }
    p.border(scene, LINE, Fixed::ONE, Fixed::ZERO);
}

#[crate::view(
    component = EchoModalSurface,
    name = "EchoModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    model: model!(component.model, watch(modal)),
    sky: res!(Backdrop),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    if model.modal() == EchoModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 29, 480, 291),
        Color::rgba(24, 27, 48, 224),
        Fixed::ZERO,
    );
    painter.fill(PANEL_RECT, PANEL, Fixed::from_int(7));
    painter.border(PANEL_RECT, LINE, Fixed::ONE, Fixed::from_int(7));
    painter.line(Point::new(52, 76), Point::new(428, 76), LINE, Fixed::ONE);
    if model.modal() == EchoModal::Menu {
        paint_legend(&mut painter, &tiles);
    } else {
        let solved = model.result_len() + u8::from(!model.complete());
        paint_progress(&mut painter, &sky, &tiles, solved);
    }
}
