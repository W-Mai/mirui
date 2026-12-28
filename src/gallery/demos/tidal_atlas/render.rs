use super::state::{TideModalSurface, TideSurface};
use super::style::{
    ACCENT, BOARD_X, BOARD_Y, CELL, GAIN_TOP, LINE, PANEL_W, PANEL_X, PITCH, RACK_PITCH, RACK_Y,
    cell_origin,
};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, PanelArt, Tiles, centered};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::tidal::{BOARD_SIZE, Perk, TideModal, TideModel, Tile};
use crate::prelude::{Color, Fixed, Point, Rect};

pub(super) const DROP_HEIGHT: i32 = 18;
const FOAM: Color = Color::rgb(249, 254, 255);
const CORAL: Color = Color::rgb(236, 61, 48);
const HIGHLIGHT: Color = Color::rgb(0, 144, 241);
const GAIN_SHADE: Color = Color::rgb(255, 254, 249);
const ROCK: u8 = 8;
const SAIL: u8 = 9;
const PAPER: u8 = 11;

fn faded(color: Color, alpha: i32) -> Color {
    Color {
        a: alpha.clamp(0, 255) as u8,
        ..color
    }
}

/// Each bit is a cell, with a margin of sea on all four sides. The
/// tentative placement participates without changing the saved island.
pub(super) struct Coast([u8; 8]);

impl Coast {
    pub(super) fn survey(mut occupied: impl FnMut(usize) -> bool) -> Self {
        let mut rows = [0u8; 8];
        for i in 0..BOARD_SIZE {
            rows[1 + i / 6] |= u8::from(occupied(i)) << (1 + i % 6);
        }
        Self(rows)
    }

    pub(super) fn chart(model: &TideModel) -> Self {
        let pending = model.pending().map(usize::from);
        Self::survey(|i| model.tile(i) != Tile::Sea || pending == Some(i))
    }

    /// NW, NE, SW, SE from low bit to high bit. A tile spans four
    /// quarter-cells around a grid intersection. Diagonal pairs retain
    /// a water channel. Three occupied quarters produce a single inlet.
    pub(super) fn shore(&self, col: usize, row: usize) -> u8 {
        ((self.0[row] >> col) & 3) | (((self.0[row + 1] >> col) & 3) << 2)
    }
}

pub(super) struct Shore(pub(super) Tiles);

impl Shore {
    fn draw(&self, painter: &mut PlayPainter<'_, '_>, coast: &Coast) {
        for row in 0..=6 {
            for col in 0..=6 {
                let slot = coast.shore(col, row);
                if slot == 0 {
                    continue;
                }
                let x = BOARD_X - 1 + col as i32 * PITCH - PITCH / 2;
                let y = BOARD_Y - 1 + row as i32 * PITCH - PITCH / 2;
                self.0.draw(painter, slot, Rect::new(x, y, PITCH, PITCH));
            }
        }
    }
}

/// Keep the bases at the same height. Masts, treetops and the lighthouse
/// can reach above the top edge of the land they stand on.
fn landmark(
    p: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    tile: Tile,
    (x, y): (i32, i32),
    lift: i32,
    squash: i32,
    opacity: u8,
) {
    let (w, h) = match tile {
        Tile::Sea => return,
        Tile::Beacon => (31, 41),
        Tile::Grove => (40, 41),
        Tile::Hamlet => (37, 34),
        Tile::Field => (36, 30),
        Tile::Harbor => (39, 36),
        Tile::Lens => (34, 33),
        Tile::Lagoon => (35, 32),
        Tile::Dike => (38, 32),
    };
    let width = w + squash;
    let height = h - squash;
    p.fill(
        Rect::new(x - w / 3, y - 4, w * 2 / 3, 6),
        Color::rgba(35, 60, 28, opacity / 4),
        Fixed::from_int(3),
    );
    tiles.overlay(
        p,
        tile as u8 - 1,
        Rect::new(x - width / 2, y - height - lift, width, height),
        opacity,
    );
}

fn cursor(p: &mut PlayPainter<'_, '_>, x: i32, y: i32) {
    for (left, outer_x) in [(x, x), (x + CELL - 11, x + CELL - 3)] {
        for (top, outer_y) in [(y, y), (y + CELL - 11, y + CELL - 3)] {
            for r in [
                Rect::new(left, outer_y, 11, 3),
                Rect::new(outer_x, top, 3, 11),
            ] {
                p.fill(r.inflate(Fixed::ONE), FOAM, Fixed::ONE);
                p.fill(r, CORAL, Fixed::ONE);
            }
        }
    }
}

/// The tile falls for the first third of the beat. Its base compresses on
/// impact, then settles while the wave expands independently on the water.
pub(super) fn landing(progress: Fixed) -> (i32, i32, i32) {
    let t = (progress * 300).round().to_int().clamp(0, 300);
    let fall = t.min(100);
    let lift = DROP_HEIGHT - DROP_HEIGHT * fall * fall / 10_000;
    let hit = (t - 100).clamp(0, 72);
    let compress = hit * (72 - hit) / 259;
    let bob = (t - 164).clamp(0, 94);
    let rebound = bob * (94 - bob) / 870;
    (lift + rebound, compress, (t - 100).max(0))
}

/// A waterline of broken elliptical highlights, plus the first few droplets.
/// Integer spans keep the effect cheap without path rasterization.
fn splash(p: &mut PlayPainter<'_, '_>, x: i32, y: i32, t: i32) {
    if t == 0 || t >= 200 {
        return;
    }
    let cx = x + CELL / 2;
    let cy = y + CELL / 2 + 8;
    let spread = 200 - (200 - t) * (200 - t) / 200;
    let rx = 13 + spread / 9;
    let ry = 4 + spread / 20;
    let opacity = (200 - t) * 255 / 200;
    let foam = faded(FOAM, opacity);
    for side in [-1, 1] {
        for (u, v, span) in [
            (9, 100, 5),
            (41, 91, 7),
            (73, 68, 5),
            (92, 39, 4),
            (100, 6, 3),
            (92, -38, 3),
        ] {
            let px = cx + side * rx * u / 100 - span / 2;
            let py = cy + ry * v / 100;
            p.fill(
                Rect::new(px, py + 2, span, 1),
                faded(HIGHLIGHT, opacity / 2),
                Fixed::ZERO,
            );
            p.fill(Rect::new(px, py, span, 2), foam, Fixed::ONE);
        }
        for (delay, range, height) in [(0, 12, 25), (16, 18, 16), (41, 9, 11)] {
            let flight = t - delay;
            if !(0..118).contains(&flight) {
                continue;
            }
            let dx = 16 + range * flight / 118;
            let dy = height * flight * (118 - flight) / 3481;
            let px = cx + side * dx;
            let py = cy - dy;
            p.fill(Rect::new(px - 1, py - 1, 3, 4), foam, Fixed::ONE);
            p.fill(Rect::new(px, py - 3, 1, 2), foam, Fixed::ZERO);
        }
    }
}

fn paint_cell(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles, model: &TideModel, index: usize) {
    let (x, y) = cell_origin(index);
    let cell = Rect::new(x, y, CELL, CELL);
    if !painter.visible(cell.inflate(Fixed::from_int(DROP_HEIGHT))) {
        return;
    }
    let center = Point::new(x + CELL / 2, y + CELL / 2);
    let radius = Fixed::from_int(4);
    let tile = model.tile(index);
    let legal = model.valid(index) && !model.settled() && !model.complete();
    let marked = model.selected() == Some(index as u8) || model.pending() == Some(index as u8);
    let terrain = model.terrain(index);
    let drop = model
        .dropping()
        .filter(|&(dropping, _)| dropping == index)
        .map(|(_, fallen)| (fallen * 3 / 2).min(Fixed::ONE));
    if tile != Tile::Sea {
        let (lift, squash, _) = drop.map_or((0, 0, 0), landing);
        landmark(
            painter,
            tiles,
            tile,
            (x + CELL / 2, y + 36),
            lift.min(y - 7),
            squash,
            255,
        );
        if matches!(tile, Tile::Field | Tile::Hamlet)
            && model.tile_score(index, model.forecast()) == 0
        {
            // Flood warning under a crop or a settlement.
            painter.fill(Rect::new(x + 4, y + 39, 40, 6), FOAM, radius);
            painter.fill(Rect::new(x + 6, y + 40, 36, 4), CORAL, radius);
        }
    } else if marked {
        painter.fill(cell, Color::rgba(255, 139, 95, 114), Fixed::ONE);
        landmark(
            painter,
            tiles,
            model.offer(usize::from(model.choice())),
            (x + CELL / 2, y + 36),
            0,
            0,
            182,
        );
    } else {
        if legal {
            painter.fill(cell, Color::rgba(194, 252, 255, 47), Fixed::ZERO);
            painter.border(cell, faded(FOAM, 85), Fixed::ONE, Fixed::ZERO);
        }
        if terrain == 2 {
            tiles.overlay(painter, ROCK, centered(center, 16, 16), 137);
        }
    }
    // Small tide gauge on open water and a shaded one on light ground.
    let marks = i32::from(terrain) + 1;
    let land = tile != Tile::Sea || marked;
    if land {
        painter.fill(
            Rect::new(x + 2, y + 2, marks * 3 + 2, 7),
            Color::rgba(6, 53, 86, 166),
            Fixed::from_int(2),
        );
    }
    for mark in 0..marks {
        painter.fill(
            Rect::new(x + 3 + mark * 3, y + 6 - mark, 2, 2 + mark),
            faded(FOAM, if land || legal { 227 } else { 149 }),
            Fixed::ZERO,
        );
    }
    if marked {
        cursor(painter, x, y);
    }
    let glow = model.gain_glow();
    if model.gain(index) > 0 && glow > Fixed::ZERO {
        let alpha = (glow * 255).to_int();
        let inner = Rect::new(x + 1, y + 1, CELL - 2, CELL - 2);
        painter.border(inner, faded(FOAM, alpha), Fixed::from_int(2), radius);
        let top = y + GAIN_TOP - i32::from(model.gain_lift());
        painter.fill(
            Rect::new(x + 9, top, CELL - 18, 14),
            faded(GAIN_SHADE, alpha),
            radius,
        );
    }
}

fn paint_rack(painter: &mut PlayPainter<'_, '_>, tiles: &Tiles, model: &TideModel) {
    if model.settled() {
        let harvests = model.harvests();
        let best = i32::from(harvests.into_iter().max().unwrap_or(1)).max(1);
        let base = RACK_Y + 47;
        painter.fill(Rect::new(PANEL_X, base, PANEL_W, 1), LINE, Fixed::ZERO);
        for (i, value) in harvests.into_iter().enumerate() {
            let h = i32::from(value) * 30 / best;
            if h > 0 {
                let x = PANEL_X + i as i32 * 40 + 7;
                painter.fill(
                    Rect::new(x, base - h, 26, h),
                    if i32::from(value) == best {
                        ACCENT
                    } else {
                        LINE
                    },
                    Fixed::ONE,
                );
            }
        }
        return;
    }
    for slot in 0..3 {
        let chosen = usize::from(model.choice()) == slot;
        let lift = if chosen { 4 } else { 0 };
        let x = PANEL_X + slot as i32 * RACK_PITCH;
        let rect = Rect::new(x, RACK_Y - lift, CELL, CELL);
        let radius = Fixed::from_int(6);
        painter.fill(
            Rect::new(x, RACK_Y + 2, CELL, CELL),
            Color::rgba(17, 54, 108, 29),
            radius,
        );
        tiles.draw(painter, PAPER, rect);
        if chosen {
            painter.fill(rect, Color::rgba(0, 135, 249, 22), radius);
        }
        painter.border(
            rect,
            if chosen { HIGHLIGHT } else { LINE },
            Fixed::from_int(if chosen { 3 } else { 1 }),
            radius,
        );
        let center = Point::new(x + CELL / 2, RACK_Y - lift + CELL / 2);
        tiles.draw(
            painter,
            model.offer(slot) as u8 - 1,
            centered(center, 37, 37),
        );
    }
}

pub(super) struct Gulls(pub(super) Tiles);

/// The gull points along the tangent of its flight, including as it
/// climbs out of the spray. The wing cycle is independent of bearing.
pub(super) fn flight_slot(dx: i32, dy: i32, t: i32) -> u8 {
    let turns = Fixed::atan2(Fixed::from_int(dx), Fixed::from_int(-dy)) * 8 / Fixed::PI;
    let bearing = turns.round().to_int().rem_euclid(16) as u8;
    let beat = ((t * 23 / 200 + 8) % 12) as u8;
    beat * 16 + bearing
}

fn wake(p: &mut PlayPainter<'_, '_>, gulls: &Gulls, model: &TideModel, index: usize, t: i32) {
    if !(1..200).contains(&t) {
        return;
    }
    let (x, y) = cell_origin(index);
    let cx = x + CELL / 2;
    let cy = y + CELL / 2;
    let mut strongest = 0;
    let mut course = None;
    let reveal = (t * 7).min(255).min((200 - t) * 6);
    for (other, change) in model.neighbour_effects() {
        let (tx, ty) = cell_origin(other);
        let (dx, dy) = (tx - x, ty - y);
        if i32::from(change).abs() > strongest {
            strongest = i32::from(change).abs();
            course = Some((dx, dy));
        }
        let ink = if change > 0 {
            Color::rgb(0, 143, 124)
        } else {
            CORAL
        };
        if t < 112 {
            let along = 12 + t * 22 / 112;
            p.circle(
                Point::new(cx + dx * along / PITCH, cy + dy * along / PITCH + 4),
                Fixed::from_int(3),
                faded(FOAM, reveal),
            );
        } else {
            let r = (t - 112) * 7 / 88;
            let area = Rect::new(tx + 9 - r, ty + 9 - r, CELL - 18 + 2 * r, CELL - 18 + 2 * r);
            p.border(
                area,
                faded(FOAM, reveal),
                Fixed::from_int(2),
                Fixed::from_int(7),
            );
            let at = Point::new(tx + CELL - 10, ty + CELL - 10);
            p.circle(at, Fixed::from_int(7), faded(ink, reveal));
            p.fill(centered(at, 8, 2), faded(FOAM, reveal), Fixed::ZERO);
            if change > 0 {
                p.fill(centered(at, 2, 8), faded(FOAM, reveal), Fixed::ZERO);
            }
        }
    }
    let (start, dx, dy) = match course {
        Some((a, b)) => (cx, a, b),
        None => {
            let sign = if index % 6 < 3 { 1 } else { -1 };
            (cx - sign * 14, sign * 28, 0)
        }
    };
    // Arc above the coast. A north/south run banks out to the side,
    // keeping the silhouette clear of the tile underneath.
    let rise = if dy == 0 { (cy - 18).min(29) } else { 0 };
    let bank = if dy == 0 {
        0
    } else if index % 6 < 3 {
        27
    } else {
        -27
    };
    let curve = t * (200 - t);
    let x = start + dx * t / 200 + bank * curve / 10_000;
    let y = cy + dy * t / 200;
    let at = Point::new(x, y - rise * curve / 10_000);
    let tile = flight_slot(
        dx + 4 * bank * (100 - t) / 100,
        dy - 4 * rise * (100 - t) / 100,
        t,
    );
    p.fill(
        Rect::new(x - 4, y + 7, 9, 3),
        Color::rgba(3, 71, 153, (reveal / 3) as u8),
        Fixed::ONE,
    );
    let span = 19 + curve * 16 / 10_000;
    gulls
        .0
        .overlay(p, tile, centered(at, span, span), reveal as u8);
}

fn paint_surface(
    painter: &mut PlayPainter<'_, '_>,
    tiles: &Tiles,
    gulls: &Gulls,
    shore: &Shore,
    model: &TideModel,
) {
    let span = 6 * PITCH;
    for i in 0..=6 {
        let ink = faded(FOAM, if i == 0 || i == 6 { 175 } else { 79 });
        let x = BOARD_X - 1;
        let y = BOARD_Y - 1;
        painter.fill(Rect::new(x + i * PITCH, y, 1, span + 1), ink, Fixed::ZERO);
        painter.fill(Rect::new(x, y + i * PITCH, span + 1, 1), ink, Fixed::ZERO);
    }
    shore.draw(painter, &Coast::chart(model));
    for index in 0..BOARD_SIZE {
        paint_cell(painter, tiles, model, index);
    }
    if let Some((cell, progress)) = model.dropping() {
        let (x, y) = cell_origin(cell);
        // Keep the original 420 ms landing and let the flight finish afterwards.
        splash(painter, x, y, landing(progress * 3 / 2).2);
        let t = ((progress * 630).to_int() - 140) * 200 / 490;
        wake(painter, gulls, model, cell, t);
    }
    tiles.draw(painter, SAIL, Rect::new(PANEL_X, 47, 24, 24));
    let forecast = Rect::new(PANEL_X, 78, PANEL_W, 34);
    painter.fill(
        forecast,
        Color::rgba(218, 239, 255, 195),
        Fixed::from_int(4),
    );
    paint_rack(painter, tiles, model);
    let goal = model.goal();
    let done = i32::from(model.goal_progress().min(goal.count));
    painter.fill(Rect::new(PANEL_X, 282, PANEL_W, 3), LINE, Fixed::ZERO);
    painter.fill(
        Rect::new(
            PANEL_X,
            282,
            PANEL_W * done / i32::from(goal.count.max(1)),
            3,
        ),
        ACCENT,
        Fixed::ZERO,
    );
}

#[crate::view(component = TideSurface, name = "TideSurface", priority = 60)]
pub(super) fn surface_render(
    model: model!(component.model, watch(board_revision)),
    water: res!(Backdrop),
    gulls: res!(Gulls),
    shore: res!(Shore),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    water.draw(&mut painter, Rect::new(0, 0, 480, 320));
    paint_surface(&mut painter, &tiles, &gulls, &shore, model);
}

/// Sail the four stops in the same order as the chapter labels.
fn itinerary(p: &mut PlayPainter<'_, '_>, tiles: &Tiles, chapter: u8, finished: bool, y: i32) {
    for i in 0..3 {
        for x in 0..8 {
            p.fill(
                Rect::new(111 + i * 104 + x * 6, y, 3, 1),
                if finished || i < i32::from(chapter) {
                    ACCENT
                } else {
                    LINE
                },
                Fixed::ZERO,
            );
        }
    }
    for (i, slot) in [5, 3, 6, 4].into_iter().enumerate() {
        let current = i == usize::from(chapter) && !finished;
        let reached = finished || i <= usize::from(chapter);
        let at = Point::new(84 + 104 * i as i32, y);
        let span = if current { 42 } else { 33 };
        p.circle(
            at,
            Fixed::from_int(span / 2 + 3),
            if current {
                Color::rgb(198, 231, 251)
            } else {
                FOAM
            },
        );
        tiles.overlay(
            p,
            slot,
            centered(at, span, span),
            if reached { 255 } else { 167 },
        );
    }
}

fn lore_icon(perk: Perk) -> u8 {
    match perk {
        Perk::Forest => 0,
        Perk::Water => 3,
        Perk::Town => 2,
        Perk::Star => 4,
        Perk::Levee => 7,
        Perk::Lagoon => 5,
        Perk::Beacon => 6,
        Perk::Survey => ROCK,
    }
}

#[crate::view(
    component = TideModalSurface,
    name = "TideModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    model: model!(component.model, watch(modal)),
    page: res!(PanelArt),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    if model.modal() == TideModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(11, 41, 88, 177),
        Fixed::ZERO,
    );
    page.draw_at(paint, Rect::new(20, 36, 440, 252), transform);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(Rect::new(38, 96, 403, 1), LINE, Fixed::ZERO);
    if model.modal() == TideModal::Voyage {
        itinerary(&mut painter, &tiles, model.chapter(), model.complete(), 128);
        painter.fill(Rect::new(38, 198, 403, 1), LINE, Fixed::ZERO);
    } else if model.chapter() == 3 || model.complete() {
        itinerary(&mut painter, &tiles, model.chapter(), true, 183);
    } else {
        for (i, perk) in model.perk_offers().into_iter().enumerate() {
            tiles.draw(
                &mut painter,
                lore_icon(perk),
                Rect::new(85 + 139 * i as i32, 150, 32, 32),
            );
        }
    }
}
