use super::state::{PostModalSurface, PostSurface};
use super::style::{ACCENT, BACKGROUND, HEADER, MISS, PANEL, STAR_SLOT, STATION_COLORS};
use crate::gallery::fit_logical_canvas;
use crate::gallery::play::art::{Backdrop, Tiles, centered};
use crate::gallery::play::paint::PlayPainter;
use crate::gallery::play::post::{
    INLET_X, MAIN_Y, MAX_PARCELS, PostModal, PostModel, PostParcel, STATION_X, STATION_Y, SWITCH_X,
};
use crate::prelude::*;
use crate::render::path::Path;
use crate::types::Transform;
use crate::ui::ComputedRect;

struct RailPose {
    parcels: [Option<Cart>; MAX_PARCELS],
    flight: u8,
    levers: [Fixed; 2],
    stations: [(bool, Option<(Fixed, bool)>); 3],
}
impl RailPose {
    fn sample(model: &PostModel) -> Self {
        Self {
            flight: model.motion().air_pose(),
            parcels: core::array::from_fn(|i| model.active(i).map(Cart::sample)),
            levers: core::array::from_fn(|i| model.motion().lever(i)),
            stations: core::array::from_fn(|i| (model.station_flashing(i), model.motion().ring(i))),
        }
    }
}

#[component]
#[derive(Default)]
pub(super) struct RailDamage {
    revision: Option<u64>,
    previous: Option<RailPose>,
}

#[system(order=PreRender)]
pub(super) fn rail_damage(
    boards: query!(Entity, PostSurface, ComputedRect, mut RailDamage),
    commands: commands!(),
) {
    for (node, surface, area, mut seen) in boards {
        let revision = surface.model.visual_revision();
        if seen.revision.replace(revision) == Some(revision) {
            continue;
        }
        let now = crate::core::model::ModelHandle::read(&surface.model, RailPose::sample);
        if let Some(before) = &seen.previous {
            let fit = fit_logical_canvas(
                Rect::new(0, 0, area.0.w, area.0.h),
                Transform::IDENTITY,
                480,
                320,
            );
            let mut mark =
                |bounds: Rect| commands.invalidate_local_rect(node, fit.apply_rect_bbox(bounds));
            for (i, x) in SWITCH_X.into_iter().enumerate() {
                if before.levers[i] != now.levers[i] {
                    mark(Rect::new(x - 14, MAIN_Y - 14, 28, 28));
                }
            }
            for (i, y) in STATION_Y.into_iter().enumerate() {
                if before.stations[i] != now.stations[i] {
                    mark(Rect::new(STATION_LEFT - 18, y - 43, 126, 92));
                }
            }
            if before.flight != now.flight {
                mark(Rect::new(17, 30, 78, 82));
            }
            for (a, b) in before.parcels.into_iter().zip(now.parcels) {
                // Joining or leaving the queue already publishes a board revision.
                if let (Some(a), Some(b)) = (a, b)
                    && a != b
                {
                    let cart = |at: Cart| centered(at.center, 50, 50);
                    mark(cart(a).union(&cart(b)));
                }
            }
        }
        seen.previous = Some(now);
    }
}

pub(super) struct Carriage {
    pub(super) cars: Tiles,
    pub(super) box_wings: Tiles,
}
pub(super) const STATION_LEFT: i32 = 362;
/// The queue slots along the foot of the board.
const QUEUE_LEFT: i32 = 50;
const QUEUE_PITCH: i32 = 24;
pub(super) const QUEUE_TOP: i32 = 292;

/// The left edge of queue slot `index`.
pub(super) const fn queue_slot_left(index: usize) -> i32 {
    QUEUE_LEFT + index as i32 * QUEUE_PITCH
}

/// A five-pointed star of radius 10, centred on the origin.
static STAR: Path = crate::path!(
    "M 0 -10 L 2.351 -3.236 L 9.511 -3.09 L 3.804 1.236 L 5.878 8.09 L 0 4 L -5.878 8.09 L -3.804 1.236 L -9.511 -3.09 L -2.351 -3.236 Z"
);

/// The two bends are rasterized from the same table as the wheels. The
/// level end of a turn is a repeatable sample for every straight rail.
pub(super) struct Rails(pub(super) Backdrop);

impl Rails {
    fn straight(
        &self,
        painter: &mut PlayPainter<'_, '_>,
        from: i32,
        to: i32,
        y: i32,
        active: bool,
    ) {
        let src = Rect::new(if active { 172 } else { 364 }, 0, 12, 30);
        let dst = Rect::new(from, y - 7, to - from, 15);
        if painter.visible(dst) {
            self.0.region(painter, src, dst);
        }
    }

    fn branch(&self, painter: &mut PlayPainter<'_, '_>, x: i32, y: i32, active: bool) {
        let src = Rect::new(
            if active { 0 } else { 192 },
            if y < MAIN_Y { 0 } else { 208 },
            192,
            208,
        );
        let dst = Rect::new(x, y.min(MAIN_Y) - 7, 96, 104);
        if painter.visible(dst) {
            self.0.region(painter, src, dst);
        }
        self.straight(painter, x + 96, STATION_X, y, active);
    }

    fn draw(&self, painter: &mut PlayPainter<'_, '_>, model: &PostModel) {
        let to_a = model.switch(0) == 0;
        let to_c = model.switch(1) == 1;
        self.straight(painter, INLET_X, SWITCH_X[0], MAIN_Y, true);
        self.straight(painter, SWITCH_X[0], SWITCH_X[1], MAIN_Y, !to_a);
        self.straight(painter, SWITCH_X[1], STATION_X, MAIN_Y, !to_c);
        self.branch(painter, SWITCH_X[0], STATION_Y[0], to_a);
        self.branch(painter, SWITCH_X[1], STATION_Y[2], to_c);
    }
}

fn paint_destination_shape(
    painter: &mut PlayPainter<'_, '_>,
    target: u8,
    center: Point,
    size: i32,
) {
    let color = STATION_COLORS[usize::from(target)];
    match target {
        0 => painter.circle(center, Fixed::from_int(size), color),
        1 => painter.fill(
            Rect::new(
                center.x.to_int() - size,
                center.y.to_int() - size,
                size * 2,
                size * 2,
            ),
            color,
            Fixed::from_int(2),
        ),
        _ => {
            let top = Point::new(center.x, center.y - Fixed::from_int(size + 1));
            let left = Point::new(
                center.x - Fixed::from_int(size + 1),
                center.y + Fixed::from_int(size),
            );
            let right = Point::new(
                center.x + Fixed::from_int(size + 1),
                center.y + Fixed::from_int(size),
            );
            painter.line(top, left, color, Fixed::from_int(2));
            painter.line(left, right, color, Fixed::from_int(2));
            painter.line(right, top, color, Fixed::from_int(2));
        }
    }
}

/// Station letters as 5 x 7 pixel glyphs, one row per byte, high bit on the left.
const LETTERS: [[u8; 7]; 3] = [
    [
        0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
    ],
    [
        0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
    ],
    [
        0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110,
    ],
];

/// Paints the letter of `target` centred on `center`, snapped to whole pixels
/// so it stays as sharp as the text around it.
fn paint_letter(painter: &mut PlayPainter<'_, '_>, target: u8, center: Point) {
    let color = STATION_COLORS[usize::from(target)];
    let left = center.x.round().to_int() - 2;
    let top = center.y.round().to_int() - 3;
    let glyph = LETTERS[usize::from(target).min(LETTERS.len() - 1)];
    for (row, bits) in glyph.iter().enumerate() {
        for column in 0..5 {
            if bits & (0b10000 >> column) != 0 {
                painter.fill(
                    Rect::new(left + column, top + row as i32, 1, 1),
                    color,
                    Fixed::ZERO,
                );
            }
        }
    }
}

/// Offset the mailbag from the midpoint along the wheelbase normal.
/// Use the full direction for the hub, and only quantize the painted pose.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Cart {
    pub(super) center: Point,
    pub(super) grade: u8,
    wheel: u8,
    target: u8,
}

impl Cart {
    pub(super) fn on_rails([back, front]: [Point; 2], target: u8, travel: Fixed) -> Self {
        let dx = front.x - back.x;
        let dy = front.y - back.y;
        let span = (dx * dx + dy * dy).sqrt().max(Fixed::ONE);
        let above = |a: Fixed, b: Fixed, n: Fixed| ((a + b) / 2 + n * 10 / span).round();
        let center = Point::new(above(back.x, front.x, dy), above(back.y, front.y, -dx));
        let angle = Fixed::atan2(dy, dx) * 180 / Fixed::PI;
        let grade = ((angle * 6 / 65).round().to_int() + 6).clamp(0, 12) as u8;
        // Twelve poses per revolution at a rolling circumference of 18 logical pixels.
        let wheel = ((travel * 2).to_int() / 3 % 12) as u8;
        Self {
            center,
            grade,
            wheel,
            target,
        }
    }

    fn sample(parcel: PostParcel) -> Self {
        Self::on_rails(parcel.contacts(), parcel.target(), parcel.odometer())
    }

    fn draw(self, p: &mut PlayPainter<'_, '_>, cars: &Carriage) {
        let center = self.center;
        cars.cars
            .draw(p, self.grade * 12 + self.wheel, centered(center, 44, 44));
        paint_destination_shape(p, self.target, center, 3);
        let tag = Point::new(
            center.x + Fixed::from_int(5 + i32::from(self.grade) - 6),
            center.y - Fixed::from_int(16),
        );
        p.circle(
            tag,
            Fixed::from_int(7),
            STATION_COLORS[usize::from(self.target)],
        );
        p.circle(tag, Fixed::from_int(6), PANEL);
        paint_letter(p, self.target, tag);
    }
}

fn plaque(p: &mut PlayPainter<'_, '_>, area: Rect, fill: Color) {
    let r = Fixed::from_int(6);
    p.fill(
        Rect::new(area.x, area.y + Fixed::from_int(2), area.w, area.h),
        Color::rgba(17, 44, 85, 93),
        r,
    );
    p.fill(area, fill, r);
    p.border(area, Color::rgb(207, 172, 128), Fixed::ONE, r);
}

/// A circle outline of `radius` around `center`.
fn ring(center: Point, radius: Fixed) -> Rect {
    Rect {
        x: center.x - radius,
        y: center.y - radius,
        w: radius * 2,
        h: radius * 2,
    }
}

/// A station box with its shape, and the ring of the last parcel it took:
/// in its own colour when right, in red with a cross when wrong.
fn paint_station(
    painter: &mut PlayPainter<'_, '_>,
    model: &PostModel,
    station: usize,
    tiles: &Tiles,
) {
    let y = STATION_Y[station];
    let color = STATION_COLORS[station];
    // The brass sleeve marks the transfer from the rail to the jetty.
    for (offset, width, h, ink) in [
        (0, 6, 14, Color::rgb(156, 76, 21)),
        (1, 4, 12, Color::rgb(249, 177, 45)),
        (2, 1, 11, HEADER),
    ] {
        painter.fill(
            Rect::new(STATION_LEFT + offset, y - h / 2, width, h),
            ink,
            Fixed::ONE,
        );
    }
    let marker = Point::new(STATION_LEFT + 10, y + 13);
    let area = Rect::new(STATION_LEFT, y + 4, 105, 18);
    let bounce = model.motion().ring(station).map_or(0, |(played, ok)| {
        if ok {
            (Fixed::sin_deg(played * 180) * 5).to_int()
        } else {
            0
        }
    });
    tiles.draw(
        painter,
        (1 + station) as u8,
        Rect::new(371, y - 36 - bounce, 88, 81),
    );
    plaque(
        painter,
        area,
        if model.station_flashing(station) {
            Color::rgb(255, 251, 183)
        } else {
            BACKGROUND
        },
    );
    paint_destination_shape(painter, station as u8, marker, 5);
    let Some((progress, correct)) = model.motion().ring(station) else {
        return;
    };
    let alpha = (Fixed::from_int(230) * (Fixed::ONE - progress))
        .to_int()
        .clamp(0, 255) as u8;
    let tint = Color {
        a: alpha,
        ..if correct { color } else { MISS }
    };
    let radius = Fixed::from_int(9) + Fixed::from_int(16) * progress;
    painter.border(ring(marker, radius), tint, Fixed::from_int(2), radius);
    if !correct {
        let arm = Fixed::from_int(7);
        painter.line(
            Point::new(marker.x - arm, marker.y - arm),
            Point::new(marker.x + arm, marker.y + arm),
            tint,
            Fixed::from_int(2),
        );
        painter.line(
            Point::new(marker.x - arm, marker.y + arm),
            Point::new(marker.x + arm, marker.y - arm),
            tint,
            Fixed::from_int(2),
        );
    }
}

/// A switch disc with its lever pointing `angle` degrees off the main rail.
fn paint_switch(painter: &mut PlayPainter<'_, '_>, x: i32, angle: Fixed, tiles: &Tiles) {
    let at = Point::new(x, MAIN_Y);
    painter.circle(
        Point::new(x, MAIN_Y + 3),
        Fixed::from_int(18),
        Color::rgba(15, 65, 135, 95),
    );
    tiles.draw(painter, 8, centered(at, 38, 38));
    let turn = Transform::translate(at.x, at.y).compose(&Transform::rotate_deg(angle));
    let mut lever = painter.transformed(turn);
    lever.line(
        Point::new(-8, 0),
        Point::new(8, 0),
        BACKGROUND,
        Fixed::from_int(3),
    );
    for dy in [-7, 7] {
        lever.line(
            Point::new(8, 0),
            Point::new(1, dy),
            BACKGROUND,
            Fixed::from_int(3),
        );
    }
}

fn paint_post_surface(
    painter: &mut PlayPainter<'_, '_>,
    model: &PostModel,
    sky: &Backdrop,
    rails: &Rails,
    tiles: &Tiles,
    cars: &Carriage,
) {
    sky.draw(painter, Rect::new(0, 0, 480, 320));
    if model.modal() != PostModal::None {
        return;
    }
    plaque(painter, Rect::new(4, 3, 285, 26), HEADER);
    tiles.draw(painter, 7, Rect::new(187, 4, 23, 23));
    plaque(painter, Rect::new(5, 286, 468, 29), HEADER);
    let flight = model.motion().air_pose();
    let float = (Fixed::sin_deg(Fixed::from_int(i32::from(flight) * 30 - 45)) * 4)
        .round()
        .to_int();
    cars.box_wings
        .draw(painter, flight, Rect::new(18, 34 + float, 76, 76));
    rails.draw(painter, model);
    for station in 0..3 {
        paint_station(painter, model, station, tiles);
    }
    for (switch, x) in SWITCH_X.into_iter().enumerate() {
        paint_switch(painter, x, model.motion().lever(switch), tiles);
        let left = if switch == 0 { x - 12 } else { x - 26 };
        plaque(painter, Rect::new(left, MAIN_Y + 20, 24, 14), HEADER);
    }
    for index in 0..usize::from(model.active_len()) {
        if let Some(parcel) = model.active(index) {
            Cart::sample(parcel).draw(painter, cars);
        }
    }
    tiles.draw(painter, 0, Rect::new(0, MAIN_Y - 45, 65, 80));
    plaque(painter, Rect::new(18, MAIN_Y + 18, 30, 16), HEADER);
    if !model.started()
        && let Some(target) = model.queued(0)
    {
        Cart::on_rails(
            [Point::new(95, MAIN_Y), Point::new(105, MAIN_Y)],
            target,
            Fixed::ZERO,
        )
        .draw(painter, cars);
    }
    for index in 0..5 {
        if let Some(target) = model.queued(index) {
            let x = queue_slot_left(index);
            let color = STATION_COLORS[usize::from(target)];
            let envelope = Rect::new(x, QUEUE_TOP + 1, 20, 16);
            painter.fill(envelope, Color { a: 34, ..color }, Fixed::from_int(2));
            painter.border(envelope, color, Fixed::ONE, Fixed::from_int(2));
            for side in [0, 19] {
                painter.line(
                    Point::new(x + side, QUEUE_TOP + 2),
                    Point::new(x + 10, QUEUE_TOP + 11),
                    color,
                    Fixed::ONE,
                );
            }
            painter.circle(Point::new(x + 9, QUEUE_TOP + 9), Fixed::from_int(5), HEADER);
        }
    }
}

#[crate::view(component = PostSurface, name = "PostSurface", priority = 60)]
pub(super) fn surface_render(
    sky: res!(Backdrop),
    rails: res!(Rails),
    tiles: res!(Tiles),
    cars: res!(Carriage),
    model: model!(component.model, watch(board_revision, modal)),
    paint: paint!(),
) {
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    paint_post_surface(&mut painter, model, &sky, &rails, &tiles, &cars);
}

pub(super) struct Envelope(pub(super) Backdrop);

pub(super) const fn stamp_position(shift: u8) -> (i32, i32) {
    (36 + (shift % 3) as i32 * 138, 88 + (shift / 3) as i32 * 91)
}

fn collection(p: &mut PlayPainter<'_, '_>, tiles: &Tiles, current: u8) {
    for (i, icon) in [0, 1, 4, 2, 3, 7].into_iter().enumerate() {
        let (x, y) = stamp_position(i as u8);
        let rect = Rect::new(x, y, 130, 84);
        tiles.draw(p, 9, rect);
        let selected = i == usize::from(current);
        if selected {
            p.border(rect, ACCENT, Fixed::from_int(2), Fixed::from_int(4));
            p.fill(Rect::new(x + 6, y + 6, 4, 16), MISS, Fixed::ONE);
        }
        tiles.draw(p, icon, Rect::new(x + 50, y + 5, 30, 29));
    }
}

/// The panel a dialog sits on: the shift list needs the most room.
pub(super) fn modal_frame(modal: PostModal) -> Rect {
    if modal == PostModal::Shifts {
        Rect::new(17, 30, 446, 268)
    } else {
        Rect::new(17, 65, 446, 206)
    }
}

fn paint_star(painter: &mut PlayPainter<'_, '_>, center: Point, radius: Fixed, color: Color) {
    let size = radius / Fixed::from_int(10);
    painter
        .transformed(
            Transform::translate(center.x, center.y).compose(&Transform::scale(size, size)),
        )
        .fill_path(&STAR, color);
}

#[crate::view(
    component = PostModalSurface,
    name = "PostModalSurface",
    priority = 70
)]
pub(super) fn modal_render(
    model: model!(component.model, watch(visual_revision)),
    page: res!(Envelope),
    tiles: res!(Tiles),
    paint: paint!(),
) {
    if model.modal() == PostModal::None {
        return;
    }
    paint.set_background_handled(true);
    let transform = fit_logical_canvas(paint.rect(), paint.transform(), 480, 320);
    let mut painter = PlayPainter::new(paint, transform);
    painter.fill(
        Rect::new(0, 0, 480, 320),
        Color::rgba(15, 49, 108, 145),
        Fixed::ZERO,
    );
    let frame = modal_frame(model.modal());
    page.0.draw(&mut painter, frame);
    if model.modal() == PostModal::Shifts {
        collection(&mut painter, &tiles, model.shift());
    } else if model.modal() == PostModal::Reset {
        tiles.draw(&mut painter, 7, Rect::new(324, 109, 98, 92));
    }
    if model.modal() == PostModal::Summary {
        painter.line(
            Point::new(239, 113),
            Point::new(239, 200),
            Color::rgb(178, 198, 222),
            Fixed::ONE,
        );
        // The star lands on the stamp.
        let center = Point::new(411, 145);
        tiles.draw(&mut painter, 9, centered(center, 52, 55));
        let radius = Fixed::from_int(15);
        paint_star(&mut painter, center, radius, STAR_SLOT);
        let scale = model.motion().star();
        if scale > Fixed::ZERO {
            paint_star(&mut painter, center, radius * scale, STATION_COLORS[0]);
        }
    }
}
